use anyhow::Result;
use clap::Args;
use colored::Colorize;
use sqlx::PgPool;
use std::path::PathBuf;

use crate::{db, enex};

#[derive(Args)]
pub struct ImportArgs {
    /// Path to the .enex file (or a directory of .enex files)
    pub path: PathBuf,

    /// Notebook to import notes into.
    /// If omitted, each note is imported into a notebook named after the .enex file.
    #[arg(short, long)]
    pub notebook: Option<String>,

    /// Create the target notebook if it doesn't already exist
    #[arg(long, default_value_t = true)]
    pub create_notebook: bool,

    /// Skip notes whose title already exists in the target notebook
    #[arg(long)]
    pub skip_duplicates: bool,

    /// Show a preview of what would be imported without writing to the database
    #[arg(long)]
    pub dry_run: bool,
}

pub async fn run(args: ImportArgs, pool: &PgPool) -> Result<()> {
    // Collect all .enex files to process
    let files: Vec<PathBuf> = if args.path.is_dir() {
        std::fs::read_dir(&args.path)?
            .filter_map(|entry| {
                let entry = entry.ok()?;
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("enex") {
                    Some(path)
                } else {
                    None
                }
            })
            .collect()
    } else {
        vec![args.path.clone()]
    };

    if files.is_empty() {
        anyhow::bail!("No .enex files found at '{}'", args.path.display());
    }

    println!(
        "{} Found {} .enex file(s) to import",
        "→".cyan(),
        files.len().to_string().bold()
    );
    if args.dry_run {
        println!("{}", "  [DRY RUN — no changes will be written]\n".yellow());
    }

    let mut total_notes = 0usize;
    let mut total_imported = 0usize;
    let mut total_skipped = 0usize;
    let mut total_errors = 0usize;

    for file_path in &files {
        let file_stem = file_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Imported");

        // Determine target notebook name
        let notebook_name = args
            .notebook
            .clone()
            .unwrap_or_else(|| file_stem.to_string());

        println!(
            "\n{} Parsing: {}",
            "▶".blue(),
            file_path.display().to_string().dimmed()
        );

        let notes = match enex::parse_file(file_path) {
            Ok(n) => n,
            Err(e) => {
                eprintln!("  {} Failed to parse file: {e}", "✗".red());
                total_errors += 1;
                continue;
            }
        };

        println!(
            "  {} notes found → notebook '{}'",
            notes.len().to_string().bold(),
            notebook_name.cyan()
        );
        total_notes += notes.len();

        if args.dry_run {
            for n in &notes {
                println!(
                    "    {} [{}] {}",
                    "•".dimmed(),
                    n.tags.join(", ").blue(),
                    n.title.green()
                );
            }
            total_imported += notes.len();
            continue;
        }

        // Ensure the notebook exists
        let notebook = ensure_notebook(pool, &notebook_name, args.create_notebook).await?;
        let _ = notebook; // we only need the side effect

        for note in notes {
            let title = if note.title.is_empty() {
                "(Untitled)".to_string()
            } else {
                note.title.clone()
            };

            // Duplicate check
            if args.skip_duplicates {
                let exists: bool = sqlx::query_scalar!(
                    r#"
                    SELECT EXISTS (
                        SELECT 1 FROM notes n
                        JOIN notebooks nb ON nb.id = n.notebook_id
                        WHERE nb.name = $1 AND n.title = $2
                    ) AS "exists!"
                    "#,
                    notebook_name,
                    title,
                )
                .fetch_one(pool)
                .await?;

                if exists {
                    println!("    {} (skipped — duplicate) {}", "–".yellow(), title.dimmed());
                    total_skipped += 1;
                    continue;
                }
            }

            // Insert the note
            let content = note.content.trim().to_string();
            let created_note = match db::create_note(pool, &notebook_name, &title, &content).await {
                Ok(n) => n,
                Err(e) => {
                    eprintln!("    {} Failed to import '{}': {e}", "✗".red(), title);
                    total_errors += 1;
                    continue;
                }
            };

            // Backfill the original Evernote timestamps if available.
            // (created_at / updated_at default to NOW() from the DB trigger; override them here.)
            if note.created_at.is_some() || note.updated_at.is_some() {
                let _ = sqlx::query!(
                    "UPDATE notes SET created_at = COALESCE($1, created_at), updated_at = COALESCE($2, updated_at) WHERE id = $3",
                    note.created_at,
                    note.updated_at,
                    created_note.id,
                )
                .execute(pool)
                .await;
            }

            // Apply tags
            if !note.tags.is_empty() {
                if let Err(e) = db::add_tags_to_note(pool, created_note.id, &note.tags).await {
                    eprintln!("    {} Warning: could not add tags to '{}': {e}", "⚠".yellow(), title);
                }
            }

            // Store author / source-url as a prepended header in content if present
            // (We already imported content above; optionally enrich it here.)
            let mut meta_lines = vec![];
            if let Some(ref author) = note.author {
                meta_lines.push(format!("Author: {author}"));
            }
            if let Some(ref url) = note.source_url {
                meta_lines.push(format!("Source: {url}"));
            }
            if !meta_lines.is_empty() {
                let enriched = format!(
                    "{}\n{}\n\n{}",
                    meta_lines.join("\n"),
                    "─".repeat(40),
                    content
                );
                let _ = sqlx::query!(
                    "UPDATE notes SET content = $1 WHERE id = $2",
                    enriched,
                    created_note.id
                )
                .execute(pool)
                .await;
            }

            let tag_display = if note.tags.is_empty() {
                String::new()
            } else {
                format!(" [{}]", note.tags.join(", ").blue())
            };

            println!(
                "    {} {}{tag_display}",
                "✓".green(),
                title.green()
            );
            total_imported += 1;
        }
    }

    // Summary
    println!();
    println!("{}", "─".repeat(50));
    println!(
        "{} Import complete: {} imported, {} skipped, {} errors  (of {} total notes across {} file(s))",
        "✓".green().bold(),
        total_imported.to_string().green().bold(),
        total_skipped.to_string().yellow(),
        total_errors.to_string().red(),
        total_notes,
        files.len(),
    );

    Ok(())
}

/// Return the notebook, creating it first if `create` is true and it doesn't exist.
async fn ensure_notebook(pool: &PgPool, name: &str, create: bool) -> Result<crate::models::Notebook> {
    match db::get_notebook_by_name(pool, name).await {
        Ok(nb) => Ok(nb),
        Err(_) if create => {
            println!("  {} Creating notebook '{}'", "+".cyan(), name.cyan());
            db::create_notebook(pool, name, None, None).await
        }
        Err(e) => Err(e),
    }
}
