use colored::Colorize;
use comfy_table::{presets::UTF8_FULL, Cell, Color, ContentArrangement, Table};

use crate::models::{Note, NoteWithMeta, Notebook, Tag};

pub fn print_notebooks(notebooks: &[Notebook]) {
    if notebooks.is_empty() {
        println!("{}", "No notebooks found. Create one with: nevernote notebook new <name>".yellow());
        return;
    }

    let mut table = Table::new();
    table
        .load_preset(UTF8_FULL)
        .set_content_arrangement(ContentArrangement::Dynamic)
        .set_header(vec![
            Cell::new("Name").fg(Color::Cyan),
            Cell::new("Stack").fg(Color::Cyan),
            Cell::new("Description").fg(Color::Cyan),
            Cell::new("Updated").fg(Color::Cyan),
        ]);

    let mut last_stack: Option<String> = None;

    for nb in notebooks {
        let stack_str = nb.stack.clone().unwrap_or_default();

        // Print a stack separator row
        if nb.stack.is_some() && Some(&stack_str) != last_stack.as_ref() {
            last_stack = Some(stack_str.clone());
        }

        table.add_row(vec![
            Cell::new(&nb.name).fg(Color::Green),
            Cell::new(nb.stack.as_deref().unwrap_or("—")),
            Cell::new(nb.description.as_deref().unwrap_or("—")),
            Cell::new(nb.updated_at.format("%Y-%m-%d %H:%M").to_string()),
        ]);
    }

    println!("{table}");
    println!("{} notebook(s)", notebooks.len().to_string().bold());
}

pub fn print_notes(notes: &[NoteWithMeta]) {
    if notes.is_empty() {
        println!("{}", "No notes found.".yellow());
        return;
    }

    let mut table = Table::new();
    table
        .load_preset(UTF8_FULL)
        .set_content_arrangement(ContentArrangement::Dynamic)
        .set_header(vec![
            Cell::new("ID (short)").fg(Color::Cyan),
            Cell::new("Title").fg(Color::Cyan),
            Cell::new("Notebook").fg(Color::Cyan),
            Cell::new("Tags").fg(Color::Cyan),
            Cell::new("Updated").fg(Color::Cyan),
        ]);

    for note in notes {
        let id_short = &note.id.to_string()[..8];
        let pin = if note.is_pinned { "📌 " } else { "" };
        table.add_row(vec![
            Cell::new(id_short).fg(Color::DarkGrey),
            Cell::new(format!("{pin}{}", note.title)).fg(Color::Green),
            Cell::new(&note.notebook_name),
            Cell::new(note.tags.as_deref().unwrap_or("—")),
            Cell::new(note.updated_at.format("%Y-%m-%d %H:%M").to_string()),
        ]);
    }

    println!("{table}");
    println!("{} note(s)", notes.len().to_string().bold());
}

pub fn print_note_full(note: &Note, tags: &[Tag], notebook_name: &str) {
    println!();
    println!(
        "{} {}",
        "📓".to_string(),
        notebook_name.cyan()
    );
    println!("{}", "─".repeat(60));
    println!("{}", note.title.bold().green());
    if note.is_pinned {
        println!("{}", "📌 Pinned".yellow());
    }
    if !tags.is_empty() {
        let tag_str: Vec<_> = tags.iter().map(|t| format!("#{}", t.name)).collect();
        println!("{}", tag_str.join("  ").blue());
    }
    println!(
        "{} {} | {}",
        "ID:".dimmed(),
        note.id.to_string().dimmed(),
        note.updated_at.format("%Y-%m-%d %H:%M:%S UTC").to_string().dimmed()
    );
    println!("{}", "─".repeat(60));
    println!();
    println!("{}", note.content);
    println!();
}

pub fn print_tags(tags: &[(Tag, i64)]) {
    if tags.is_empty() {
        println!("{}", "No tags found.".yellow());
        return;
    }

    let mut table = Table::new();
    table
        .load_preset(UTF8_FULL)
        .set_content_arrangement(ContentArrangement::Dynamic)
        .set_header(vec![
            Cell::new("Tag").fg(Color::Cyan),
            Cell::new("Notes").fg(Color::Cyan),
            Cell::new("Created").fg(Color::Cyan),
        ]);

    for (tag, count) in tags {
        table.add_row(vec![
            Cell::new(format!("#{}", tag.name)).fg(Color::Blue),
            Cell::new(count.to_string()),
            Cell::new(tag.created_at.format("%Y-%m-%d").to_string()),
        ]);
    }

    println!("{table}");
}

pub fn print_search_results(notes: &[NoteWithMeta]) {
    if notes.is_empty() {
        println!("{}", "No matching notes found.".yellow());
        return;
    }

    let mut table = Table::new();
    table
        .load_preset(UTF8_FULL)
        .set_content_arrangement(ContentArrangement::Dynamic)
        .set_header(vec![
            Cell::new("ID (short)").fg(Color::Cyan),
            Cell::new("Title").fg(Color::Cyan),
            Cell::new("Notebook").fg(Color::Cyan),
            Cell::new("Tags").fg(Color::Cyan),
            Cell::new("Preview").fg(Color::Cyan),
        ]);

    for note in notes {
        let id_short = &note.id.to_string()[..8];
        let pin = if note.is_pinned { "📌 " } else { "" };
        let preview = note
            .content_preview
            .as_deref()
            .unwrap_or("")
            .replace('\n', " ");

        table.add_row(vec![
            Cell::new(id_short).fg(Color::DarkGrey),
            Cell::new(format!("{pin}{}", note.title)).fg(Color::Green),
            Cell::new(&note.notebook_name),
            Cell::new(note.tags.as_deref().unwrap_or("—")),
            Cell::new(preview),
        ]);
    }

    println!("{table}");
    println!("{} result(s)", notes.len().to_string().bold());
}
