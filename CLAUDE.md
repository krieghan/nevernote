# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Build & Run

```bash
# Build
cargo build
cargo build --release

# Run (requires PostgreSQL and DATABASE_URL in .env)
cargo run -- <subcommand>

# Install globally
cargo install --path .
```

## Database Setup

Migrations run automatically on startup via `sqlx::migrate!`. The `.env` file must contain `DATABASE_URL`:

```
DATABASE_URL=postgres://user:pass@localhost/nevernote
```

To manage migrations manually (optional):
```bash
cargo install sqlx-cli --no-default-features --features postgres
sqlx migrate run
```

## Architecture

The binary is `nevernote`. On startup, `main.rs` connects to PostgreSQL, runs pending migrations, parses CLI args with `clap`, and dispatches to the appropriate command handler.

**Key modules:**
- `src/db.rs` — all SQL queries using `sqlx::query!` / `sqlx::query_as!` macros
- `src/models.rs` — data structs (`Notebook`, `Note`, `Tag`, `NoteWithMeta`) deriving `sqlx::FromRow` + `Serialize`/`Deserialize`
- `src/commands/` — one file per subcommand (`notebook`, `note`, `tag`, `search`, `import`); each exposes a `run(cmd, pool)` async fn
- `src/api.rs` — Axum REST API (`/api/*`) consumed by the web UI; shares the same `db` module
- `src/enex.rs` — Evernote `.enex` XML parser (quick-xml + scraper for HTML stripping)
- `src/display.rs` — terminal table rendering (comfy-table + colored)
- `src/error.rs` — `NotableError` enum (thiserror); most command code uses `anyhow::Result`
- `src/frontend.html` — single-file web UI, embedded at compile time via `include_str!`

**Data flow for `nevernote serve`:** the `serve` function in `main.rs` starts Axum, serving `frontend.html` at `/` and mounting the API router from `api.rs`. The frontend communicates exclusively through the REST API.

**Short IDs:** notes can be addressed by the first 8 characters of their UUID anywhere in the CLI. Lookups expand the prefix to full UUIDs via `db.rs`.

**Full-text search** uses PostgreSQL `tsvector` with a GIN index on `notes.search_vector`. The column is kept up-to-date by a DB trigger defined in `migrations/001_initial_schema.sql`.

## Frontend

`src/frontend.html` is a self-contained single-page app (vanilla JS, no build step). Edit it directly; it is embedded into the binary at compile time. The git-tracked copy lives at `src/frontend.html`; there is also a `frontend.html` at the repo root (currently deleted per git status).
