mod db;
mod models;
mod commands;
mod display;
mod error;
mod enex;
mod api;

use anyhow::Result;
use clap::{Parser, Subcommand};
use dotenvy::dotenv;
use sqlx::postgres::PgPoolOptions;
use std::env;

/// Nevernote — a fast, local-first note manager backed by PostgreSQL
#[derive(Parser)]
#[command(name = "nevernote", version, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Manage notebooks
    #[command(subcommand)]
    Notebook(commands::notebook::NotebookCmd),
    /// Manage notes
    #[command(subcommand)]
    Note(commands::note::NoteCmd),
    /// Manage tags
    #[command(subcommand)]
    Tag(commands::tag::TagCmd),
    /// Search notes by full-text query and/or tags
    Search(commands::search::SearchArgs),
    /// Import notes from an Evernote .enex export file
    Import(commands::import::ImportArgs),
    /// Start the web UI server
    Serve {
        /// Address to listen on
        #[arg(short, long, default_value = "127.0.0.1:3000")]
        addr: String,
        /// Open browser automatically
        #[arg(long, default_value_t = true)]
        open: bool,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    dotenv().ok();
    let database_url = env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost/nevernote".to_string());
    let pool = PgPoolOptions::new()
        .max_connections(10)
        .connect(&database_url)
        .await
        .map_err(|e| anyhow::anyhow!(
            "Failed to connect to database: {}\n\nSet DATABASE_URL or ensure PostgreSQL is running.", e
        ))?;
    sqlx::migrate!("./migrations").run(&pool).await?;
    let cli = Cli::parse();
    match cli.command {
        Cmd::Notebook(cmd) => commands::notebook::run(cmd, &pool).await?,
        Cmd::Note(cmd)     => commands::note::run(cmd, &pool).await?,
        Cmd::Tag(cmd)      => commands::tag::run(cmd, &pool).await?,
        Cmd::Search(args)  => commands::search::run(args, &pool).await?,
        Cmd::Import(args)  => commands::import::run(args, &pool).await?,
        Cmd::Serve { addr, open } => serve(pool, addr, open).await?,
    }
    Ok(())
}

async fn serve(pool: sqlx::PgPool, addr: String, open_browser: bool) -> Result<()> {
    use axum::{routing::get, Router};
    use tower_http::cors::CorsLayer;
    const HTML: &str = include_str!("frontend.html");
    let app = Router::new()
        .route("/", get(|| async { axum::response::Html(HTML) }))
        .merge(api::router(pool))
        .layer(CorsLayer::permissive());
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    let url = format!("http://{}", addr);
    println!("┌─────────────────────────────────────────┐");
    println!("│  NEVERNOTE  //  web ui                  │");
    println!("│                                         │");
    println!("│  listening on  {}              │", url);
    println!("│  ctrl+c to stop                         │");
    println!("└─────────────────────────────────────────┘");
    if open_browser { let _ = open_url(&url); }
    axum::serve(listener, app).await?;
    Ok(())
}

fn open_url(url: &str) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    std::process::Command::new("open").arg(url).spawn()?;
    #[cfg(target_os = "linux")]
    std::process::Command::new("xdg-open").arg(url).spawn()?;
    #[cfg(target_os = "windows")]
    std::process::Command::new("cmd").args(["/c", "start", url]).spawn()?;
    Ok(())
}
