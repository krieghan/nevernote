use anyhow::Result;
use clap::Subcommand;
use colored::Colorize;
use sqlx::PgPool;

use crate::{db, display};

#[derive(Subcommand)]
pub enum NotebookCmd {
    /// Create a new notebook
    New {
        /// Notebook name
        name: String,
        /// Optional description
        #[arg(short, long)]
        description: Option<String>,
        /// Optional stack (group) name
        #[arg(short, long)]
        stack: Option<String>,
    },
    /// List all notebooks
    List,
    /// Rename a notebook
    Rename {
        /// Current name
        old_name: String,
        /// New name
        new_name: String,
    },
    /// Delete a notebook (and all its notes)
    Delete {
        /// Notebook name
        name: String,
        /// Skip confirmation prompt
        #[arg(short, long)]
        force: bool,
    },
}

pub async fn run(cmd: NotebookCmd, pool: &PgPool) -> Result<()> {
    match cmd {
        NotebookCmd::New { name, description, stack } => {
            let nb = db::create_notebook(pool, &name, description.as_deref(), stack.as_deref()).await?;
            println!("{} Created notebook '{}'", "✓".green(), nb.name.bold());
        }

        NotebookCmd::List => {
            let notebooks = db::list_notebooks(pool).await?;
            display::print_notebooks(&notebooks);
        }

        NotebookCmd::Rename { old_name, new_name } => {
            let nb = db::rename_notebook(pool, &old_name, &new_name).await?;
            println!("{} Renamed '{}' → '{}'", "✓".green(), old_name, nb.name.bold());
        }

        NotebookCmd::Delete { name, force } => {
            if !force {
                println!(
                    "{} This will delete notebook '{}' and ALL its notes. Pass --force to confirm.",
                    "⚠".yellow(),
                    name.bold()
                );
                return Ok(());
            }
            db::delete_notebook(pool, &name).await?;
            println!("{} Deleted notebook '{}'", "✓".green(), name.bold());
        }
    }
    Ok(())
}
