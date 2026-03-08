use anyhow::Result;
use clap::Args;
use sqlx::PgPool;
use uuid::Uuid;

use crate::{db, display};

#[derive(Args)]
pub struct SearchArgs {
    /// Full-text search query (searches title + content)
    #[arg(short, long)]
    pub query: Option<String>,

    /// Filter by tag(s) — a note must have ALL listed tags
    #[arg(short, long, value_delimiter = ',')]
    pub tags: Vec<String>,

    /// Restrict search to a specific notebook
    #[arg(short, long)]
    pub notebook: Option<String>,
}

pub async fn run(args: SearchArgs, pool: &PgPool, user_id: Uuid) -> Result<()> {
    if args.query.is_none() && args.tags.is_empty() && args.notebook.is_none() {
        anyhow::bail!("Provide at least one of --query, --tags, or --notebook");
    }

    let results = db::search_notes(
        pool,
        user_id,
        args.query.as_deref(),
        &args.tags,
        args.notebook.as_deref(),
    )
    .await?;

    display::print_search_results(&results);
    Ok(())
}
