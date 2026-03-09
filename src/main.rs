mod auth;
mod db;
mod models;
mod commands;
mod display;
mod error;
mod enex;
mod export;
mod api;

use anyhow::Result;
use clap::{Parser, Subcommand};
use dotenvy::dotenv;
use sqlx::postgres::PgPoolOptions;
use std::env;
use uuid::Uuid;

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

    let jwt_secret = env::var("JWT_SECRET")
        .unwrap_or_else(|_| "change-me-in-production".to_string());
    let google_client_id     = env::var("GOOGLE_CLIENT_ID").unwrap_or_default();
    let google_client_secret = env::var("GOOGLE_CLIENT_SECRET").unwrap_or_default();

    let cli = Cli::parse();
    match cli.command {
        Cmd::Notebook(cmd) => {
            let user_id = get_cli_user_id(&pool).await?;
            commands::notebook::run(cmd, &pool, user_id).await?;
        }
        Cmd::Note(cmd) => {
            let user_id = get_cli_user_id(&pool).await?;
            commands::note::run(cmd, &pool, user_id).await?;
        }
        Cmd::Tag(cmd) => {
            let user_id = get_cli_user_id(&pool).await?;
            commands::tag::run(cmd, &pool, user_id).await?;
        }
        Cmd::Search(args) => {
            let user_id = get_cli_user_id(&pool).await?;
            commands::search::run(args, &pool, user_id).await?;
        }
        Cmd::Import(args) => {
            let user_id = get_cli_user_id(&pool).await?;
            commands::import::run(args, &pool, user_id).await?;
        }
        Cmd::Serve { addr, open } => serve(pool, jwt_secret, google_client_id, google_client_secret, addr, open).await?,
    }
    Ok(())
}

/// Resolve the CLI user from the NEVERNOTE_USER environment variable.
/// The variable should contain the user's email address.
async fn get_cli_user_id(pool: &sqlx::PgPool) -> Result<Uuid> {
    let email = env::var("NEVERNOTE_USER").map_err(|_| {
        anyhow::anyhow!(
            "NEVERNOTE_USER is not set.\n\
             Add your account email to .env:\n\
             \n  NEVERNOTE_USER=you@example.com\n\
             \nCreate an account via the web UI (nevernote serve) first."
        )
    })?;
    let user = db::get_user_by_email(pool, &email).await.map_err(|_| {
        anyhow::anyhow!(
            "No user found for NEVERNOTE_USER={email}.\n\
             Create an account via the web UI (nevernote serve) first."
        )
    })?;
    Ok(user.id)
}

async fn serve(
    pool: sqlx::PgPool,
    jwt_secret: String,
    google_client_id: String,
    google_client_secret: String,
    addr: String,
    open_browser: bool,
) -> Result<()> {
    use axum::{routing::get, Router};
    use tower_http::cors::CorsLayer;
    const HTML: &str = include_str!("frontend.html");

    // BASE_URL is used to build OAuth redirect URIs and the post-login redirect.
    // Default: derive from the listen address so local dev works with no config.
    let base_url = env::var("BASE_URL")
        .unwrap_or_else(|_| format!("http://{}", addr));

    let app = Router::new()
        .route("/", get(|| async { axum::response::Html(HTML) }))
        .merge(api::router(pool, jwt_secret, google_client_id, google_client_secret, base_url))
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
