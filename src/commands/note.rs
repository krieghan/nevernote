use anyhow::Result;
use clap::Subcommand;
use colored::Colorize;
use sqlx::PgPool;
use uuid::Uuid;

use crate::{db, display};

#[derive(Subcommand)]
pub enum NoteCmd {
    /// Create a new note
    New {
        /// Notebook to add the note to
        notebook: String,
        /// Note title
        title: String,
        /// Note body (use '-' to read from stdin)
        #[arg(short, long, default_value = "")]
        content: String,
        /// Tags to apply (comma-separated or multiple flags)
        #[arg(short, long, value_delimiter = ',')]
        tags: Vec<String>,
    },
    /// List notes in a notebook
    List {
        /// Notebook name
        notebook: String,
    },
    /// Show a note's full content
    Show {
        /// Note ID (or UUID prefix)
        id: String,
    },
    /// Update a note's title, content, or pin status
    Edit {
        /// Note ID
        id: String,
        /// New title
        #[arg(short, long)]
        title: Option<String>,
        /// New content
        #[arg(short, long)]
        content: Option<String>,
        /// Pin the note
        #[arg(long)]
        pin: bool,
        /// Unpin the note
        #[arg(long)]
        unpin: bool,
    },
    /// Add tags to a note
    Tag {
        /// Note ID
        id: String,
        /// Tag names (comma-separated or multiple flags)
        #[arg(value_delimiter = ',')]
        tags: Vec<String>,
    },
    /// Remove tags from a note
    Untag {
        /// Note ID
        id: String,
        /// Tag names
        #[arg(value_delimiter = ',')]
        tags: Vec<String>,
    },
    /// Move a note to a different notebook
    Move {
        /// Note ID
        id: String,
        /// Target notebook name
        target: String,
    },
    /// Delete a note
    Delete {
        /// Note ID
        id: String,
        /// Skip confirmation
        #[arg(short, long)]
        force: bool,
    },
}

/// Resolve a short ID prefix to a full UUID, scoped to the given user.
async fn resolve_id(pool: &PgPool, user_id: Uuid, id_str: &str) -> Result<Uuid> {
    if let Ok(uuid) = Uuid::parse_str(id_str) {
        return Ok(uuid);
    }

    let rows = sqlx::query_scalar!(
        r#"
        SELECT n.id FROM notes n
        JOIN notebooks nb ON nb.id = n.notebook_id
        WHERE n.id::text LIKE $1 AND nb.user_id = $2
        "#,
        format!("{id_str}%"),
        user_id,
    )
    .fetch_all(pool)
    .await?;

    match rows.len() {
        0 => anyhow::bail!("No note found with ID prefix '{id_str}'"),
        1 => Ok(rows[0]),
        _ => anyhow::bail!("Ambiguous ID prefix '{id_str}' — matches {} notes. Use more characters.", rows.len()),
    }
}

/// Fetch tags for a note (display only; no user check needed since note was already verified).
async fn note_tags(pool: &PgPool, note_id: Uuid) -> Result<Vec<crate::models::Tag>> {
    let tags = sqlx::query_as!(
        crate::models::Tag,
        r#"
        SELECT t.id, t.name, t.created_at FROM tags t
        JOIN note_tags nt ON nt.tag_id = t.id
        WHERE nt.note_id = $1
        ORDER BY t.name
        "#,
        note_id,
    )
    .fetch_all(pool)
    .await?;
    Ok(tags)
}

pub async fn run(cmd: NoteCmd, pool: &PgPool, user_id: Uuid) -> Result<()> {
    match cmd {
        NoteCmd::New { notebook, title, content, tags } => {
            let note = db::create_note(pool, user_id, &notebook, &title, &content).await?;
            if !tags.is_empty() {
                db::add_tags_to_note(pool, user_id, note.id, &tags).await?;
            }
            println!("{} Created note '{}' [{}]", "✓".green(), note.title.bold(), &note.id.to_string()[..8]);
        }

        NoteCmd::List { notebook } => {
            let notes = db::list_notes_in_notebook(pool, user_id, &notebook).await?;
            display::print_notes(&notes);
        }

        NoteCmd::Show { id } => {
            let uuid = resolve_id(pool, user_id, &id).await?;
            let note = db::get_note_by_id(pool, user_id, uuid).await?;
            let tags = note_tags(pool, uuid).await?;
            let nb = sqlx::query_scalar!("SELECT name FROM notebooks WHERE id = $1", note.notebook_id)
                .fetch_one(pool)
                .await?;
            display::print_note_full(&note, &tags, &nb);
        }

        NoteCmd::Edit { id, title, content, pin, unpin } => {
            let uuid = resolve_id(pool, user_id, &id).await?;
            let is_pinned = if pin { Some(true) } else if unpin { Some(false) } else { None };
            let note = db::update_note(pool, user_id, uuid, title.as_deref(), content.as_deref(), is_pinned).await?;
            println!("{} Updated note '{}' [{}]", "✓".green(), note.title.bold(), &note.id.to_string()[..8]);
        }

        NoteCmd::Tag { id, tags } => {
            let uuid = resolve_id(pool, user_id, &id).await?;
            db::add_tags_to_note(pool, user_id, uuid, &tags).await?;
            println!("{} Tagged note [{}] with: {}", "✓".green(), &id[..8.min(id.len())], tags.join(", ").blue());
        }

        NoteCmd::Untag { id, tags } => {
            let uuid = resolve_id(pool, user_id, &id).await?;
            db::remove_tags_from_note(pool, user_id, uuid, &tags).await?;
            println!("{} Removed tags from note [{}]: {}", "✓".green(), &id[..8.min(id.len())], tags.join(", "));
        }

        NoteCmd::Move { id, target } => {
            let uuid = resolve_id(pool, user_id, &id).await?;
            let note = db::move_note(pool, user_id, uuid, &target).await?;
            println!("{} Moved '{}' to notebook '{}'", "✓".green(), note.title.bold(), target.bold());
        }

        NoteCmd::Delete { id, force } => {
            if !force {
                println!("{} Pass --force to confirm deletion of note '{id}'.", "⚠".yellow());
                return Ok(());
            }
            let uuid = resolve_id(pool, user_id, &id).await?;
            db::delete_note(pool, user_id, uuid).await?;
            println!("{} Deleted note [{}]", "✓".green(), &id[..8.min(id.len())]);
        }
    }
    Ok(())
}
