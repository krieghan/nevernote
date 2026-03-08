use anyhow::Result;
use clap::Subcommand;
use colored::Colorize;
use sqlx::PgPool;
use uuid::Uuid;

use crate::{db, display};

#[derive(Subcommand)]
pub enum TagCmd {
    /// List all tags with usage counts
    List,
    /// Delete a tag (removes it from all notes)
    Delete {
        /// Tag name
        name: String,
    },
}

pub async fn run(cmd: TagCmd, pool: &PgPool, user_id: Uuid) -> Result<()> {
    match cmd {
        TagCmd::List => {
            let tags = db::list_tags(pool, user_id).await?;
            display::print_tags(&tags);
        }
        TagCmd::Delete { name } => {
            db::delete_tag(pool, user_id, &name).await?;
            println!("{} Deleted tag '{}'", "✓".green(), name.bold());
        }
    }
    Ok(())
}
