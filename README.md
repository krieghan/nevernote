# Nevernote

A fast, local-first CLI note manager inspired by Evernote, built in **Rust** with a **PostgreSQL** backend.

## Features

- 📓 **Notebooks** with optional stacks (groups)
- 📝 **Notes** with full Markdown content
- 🏷️ **Tags** — apply multiple tags to notes
- 🔍 **Full-text search** (PostgreSQL `tsvector`) across titles and content
- 📌 **Pinning** to keep important notes at the top
- 🗂️ **Move notes** between notebooks
- 🔢 **Short IDs** — use just the first 8 chars of a UUID anywhere

---

## Prerequisites

- [Rust](https://rustup.rs/) 1.75+
- PostgreSQL 14+ running locally (or accessible via URL)
- `sqlx-cli` for migration management (optional):
  ```sh
  cargo install sqlx-cli --no-default-features --features postgres
  ```

---

## Setup

```bash
# 1. Clone / enter the project
cd nevernote

# 2. Create the database
createdb nevernote

# 3. Configure connection (copy and edit)
cp .env.example .env
# Edit DATABASE_URL if needed

# 4. Build and run (migrations run automatically on first launch)
cargo build --release

# 5. Install globally (optional)
cargo install --path .
```

---

## Web UI

Nevernote includes a built-in web interface with a **dark hacker aesthetic** — phosphor-green terminal UI, CRT scanlines, and glitch effects.

```bash
# Start the server (opens browser automatically)
nevernoteserve

# Custom address
nevernoteserve --addr 0.0.0.0:8080

# Don't open browser
nevernoteserve --no-open
```

Then open [http://localhost:3000](http://localhost:3000) in your browser.

**Features:**
- Three-column layout: notebooks → notes → editor
- Live autosave (1.5s debounce after typing) with Ctrl+S
- Tag chips in-editor — type and press Enter to add, click ✕ to remove
- Click tag pills in the sidebar to filter notes
- Full-text search bar in the notes column
- Pin/unpin notes
- All the same data as the CLI, live from PostgreSQL

---



### Notebooks

```bash
# Create
nevernotenotebook new "Work"
nevernotenotebook new "Personal" --stack "Life" --description "Personal notes"

# List
nevernotenotebook list

# Rename
nevernotenotebook rename "Work" "Work 2024"

# Delete (all notes inside are also deleted)
nevernotenotebook delete "Work" --force
```

### Notes

```bash
# Create a note
nevernotenote new "Work" "Meeting notes" --content "Discussed Q3 roadmap..." --tags "work,meetings"

# Pipe content from stdin
echo "# Ideas\n- Use Rust" | nevernotenote new "Personal" "Ideas" --content -

# List notes in a notebook
nevernotenote list "Work"

# Show full note (use short ID from list)
nevernotenote show a1b2c3d4

# Edit
nevernotenote edit a1b2c3d4 --title "Updated Title" --content "New content"
nevernotenote edit a1b2c3d4 --pin     # pin the note
nevernotenote edit a1b2c3d4 --unpin   # unpin

# Tag / untag
nevernotenote tag a1b2c3d4 rust,programming,backend
nevernotenote untag a1b2c3d4 backend

# Move to another notebook
nevernotenote move a1b2c3d4 "Personal"

# Delete
nevernotenote delete a1b2c3d4 --force
```

### Tags

```bash
# List all tags with usage counts
nevernotetag list

# Delete a tag (removes from all notes, notes themselves are kept)
nevernotetag delete "old-tag"
```

### Importing from Evernote (.enex)

Export your notes from the Evernote desktop app via **File → Export Notes to Archive…** and choose the `.enex` format. Then import them into Nevernote:

```bash
# Import a single .enex file (notebook name defaults to the filename)
nevernoteimport MyNotebook.enex

# Import into a specific notebook (created automatically if needed)
nevernoteimport MyNotebook.enex --notebook "Work"

# Import an entire directory of .enex files
nevernoteimport ./evernote-exports/

# Preview what would be imported without touching the database
nevernoteimport MyNotebook.enex --dry-run

# Skip notes that already exist in the target notebook (safe re-run)
nevernoteimport MyNotebook.enex --skip-duplicates
```

**What gets imported:**

| ENEX field | Nevernote field |
|---|---|
| `<title>` | Note title |
| `<content>` (ENML/HTML) | Note content (HTML tags stripped to plain text) |
| `<created>` | `created_at` timestamp (preserved exactly) |
| `<updated>` | `updated_at` timestamp (preserved exactly) |
| `<tag>` elements | Tags (auto-created if new) |
| `<note-attributes>/<author>` | Prepended to note content |
| `<note-attributes>/<source-url>` | Prepended to note content |

Attachments (images, PDFs) embedded in ENEX files are not currently stored, but the surrounding text content is fully preserved.



```bash
# Full-text search
nevernotesearch --query "Q3 roadmap"

# Filter by tag(s)
nevernotesearch --tags "rust,backend"

# Full-text + tag filter
nevernotesearch --query "meeting" --tags "work"

# Restrict to a notebook
nevernotesearch --query "ideas" --notebook "Personal"
```

---

## Database Schema

```
notebooks          notes                tags
─────────          ─────                ────
id (UUID)          id (UUID)            id (UUID)
name               notebook_id → nb     name (unique, case-insensitive)
description        title                created_at
stack              content
created_at         is_pinned
updated_at         search_vector (GIN)  note_tags (join)
                   created_at           ─────────
                   updated_at           note_id → notes
                                        tag_id  → tags
```

Full-text search uses PostgreSQL's `tsvector` (weighted: title > content) with `websearch_to_tsquery` so natural language queries like `"meeting notes" OR roadmap` work out of the box.

---

## Architecture

```
src/
├── main.rs          # CLI entry point (clap)
├── db.rs            # All database queries (sqlx)
├── models.rs        # Data structs (sqlx::FromRow)
├── display.rs       # Terminal tables (comfy-table + colored)
├── error.rs         # Custom error types (thiserror)
└── commands/
    ├── notebook.rs  # Notebook subcommands
    ├── note.rs      # Note subcommands
    ├── tag.rs       # Tag subcommands
    └── search.rs    # Search command
migrations/
└── 001_initial_schema.sql
```
