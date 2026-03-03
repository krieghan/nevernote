//! ENEX (Evernote Export XML) parser.
//!
//! Parses files conforming to the Evernote export DTD:
//!   http://xml.evernote.com/pub/evernote-export3.dtd
//!
//! Structure:
//!   <en-export>
//!     <note>
//!       <title>…</title>
//!       <content><![CDATA[<?xml …><en-note>…HTML…</en-note>]]></content>
//!       <created>20230101T120000Z</created>
//!       <updated>20230102T083000Z</updated>
//!       <tag>rust</tag>
//!       <tag>programming</tag>
//!       <note-attributes>
//!         <author>…</author>
//!         <source-url>…</source-url>
//!       </note-attributes>
//!     </note>
//!   </en-export>

use anyhow::{Context, Result};
use chrono::{DateTime, NaiveDateTime, Utc};
use quick_xml::events::Event;
use quick_xml::reader::Reader;
use scraper::{Html, Selector};
use std::io::BufRead;
use std::path::Path;

/// One parsed note from an ENEX file.
#[derive(Debug, Default)]
pub struct EnexNote {
    pub title:      String,
    /// Plain-text content extracted from ENML (HTML tags stripped).
    pub content:    String,
    pub tags:       Vec<String>,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
    /// Optional source URL from <note-attributes>/<source-url>
    pub source_url: Option<String>,
    /// Optional author from <note-attributes>/<author>
    pub author:     Option<String>,
}

/// Parse an ENEX file from disk and return all notes it contains.
pub fn parse_file(path: &Path) -> Result<Vec<EnexNote>> {
    let raw =
        std::fs::read(path).with_context(|| format!("Cannot read file: {}", path.display()))?;

    // ENEX files are UTF-8 but may have a BOM; strip it if present.
    let slice = if raw.starts_with(&[0xEF, 0xBB, 0xBF]) {
        &raw[3..]
    } else {
        &raw[..]
    };

    parse_bytes(slice)
}

/// Parse ENEX content from a byte slice.
pub fn parse_bytes(data: &[u8]) -> Result<Vec<EnexNote>> {
    // quick-xml works with a BufReader-based reader.
    let mut reader = Reader::from_reader(std::io::BufReader::new(data));
    reader.config_mut().trim_text(true);
    // Don't expand entity references automatically — we handle CDATA ourselves.

    let mut notes: Vec<EnexNote> = Vec::new();
    let mut buf = Vec::new();

    // Simple state machine tracking which element we are currently inside.
    #[derive(Debug, PartialEq, Clone)]
    enum State {
        Root,
        InNote,
        InTitle,
        InContent,
        InCreated,
        InUpdated,
        InTag,
        InNoteAttributes,
        InAuthor,
        InSourceUrl,
        Other,
    }

    let mut state = State::Root;
    let mut current_note = EnexNote::default();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let name = std::str::from_utf8(e.name().as_ref())?.to_lowercase();
                state = match (state.clone(), name.as_str()) {
                    (State::Root, "note") => State::InNote,
                    (State::InNote, "title") => State::InTitle,
                    (State::InNote, "content") => State::InContent,
                    (State::InNote, "created") => State::InCreated,
                    (State::InNote, "updated") => State::InUpdated,
                    (State::InNote, "tag") => State::InTag,
                    (State::InNote, "note-attributes") => State::InNoteAttributes,
                    (State::InNoteAttributes, "author") => State::InAuthor,
                    (State::InNoteAttributes, "source-url") => State::InSourceUrl,
                    _ => State::Other,
                };
            }

            Ok(Event::End(ref e)) => {
                let name = std::str::from_utf8(e.name().as_ref())?.to_lowercase();
                match name.as_str() {
                    "note" => {
                        // Finalise the current note and start a new one.
                        notes.push(current_note);
                        current_note = EnexNote::default();
                        state = State::Root;
                    }
                    "note-attributes" => state = State::InNote,
                    "author" | "source-url" => state = State::InNoteAttributes,
                    "title" | "content" | "created" | "updated" | "tag" => {
                        state = State::InNote;
                    }
                    _ => {}
                }
            }

            // Plain text content
            Ok(Event::Text(ref e)) => {
                let text = e.unescape()?.into_owned();
                accumulate_text(&mut current_note, &state, &text);
            }

            // CDATA sections — used for <content> (the ENML body)
            Ok(Event::CData(ref e)) => {
                let raw_cdata = std::str::from_utf8(e.as_ref())?;
                accumulate_text(&mut current_note, &state, raw_cdata);
            }

            Ok(Event::Eof) => break,

            Err(e) => {
                return Err(anyhow::anyhow!(
                    "XML parse error at position {}: {e}",
                    reader.error_position()
                ));
            }

            _ => {} // PI, Comment, Decl, DocType — ignore
        }
        buf.clear();
    }

    Ok(notes)
}

/// Route accumulated text into the right field of the current note.
fn accumulate_text(note: &mut EnexNote, state: &State, text: &str) {
    match state {
        State::InTitle => {
            note.title.push_str(text.trim());
        }
        State::InContent => {
            // text here is the raw ENML (HTML-like XML).
            // Strip HTML tags to get plain text for storage / FTS indexing.
            let plain = enml_to_plain_text(text);
            note.content.push_str(&plain);
        }
        State::InCreated => {
            if let Some(dt) = parse_enex_date(text.trim()) {
                note.created_at = Some(dt);
            }
        }
        State::InUpdated => {
            if let Some(dt) = parse_enex_date(text.trim()) {
                note.updated_at = Some(dt);
            }
        }
        State::InTag => {
            let tag = text.trim().to_string();
            if !tag.is_empty() {
                note.tags.push(tag);
            }
        }
        State::InAuthor => {
            note.author = Some(text.trim().to_string());
        }
        State::InSourceUrl => {
            note.source_url = Some(text.trim().to_string());
        }
        _ => {}
    }
}

/// Strip ENML (which is basically XHTML) down to readable plain text.
/// Preserves newlines at block-level boundaries and list bullets.
fn enml_to_plain_text(enml: &str) -> String {
    // Use scraper to parse the HTML-like content.
    let document = Html::parse_document(enml);

    // Walk the tree in source order, emitting text with sensible whitespace.
    let mut out = String::new();
    collect_text(document.root_element(), &mut out);

    // Normalise multiple blank lines down to a single blank line.
    let re_blanks = {
        // We can't use `regex` crate here without adding it; use a simple fold instead.
        let mut result = String::new();
        let mut blank_run = 0u32;
        for line in out.lines() {
            if line.trim().is_empty() {
                blank_run += 1;
                if blank_run <= 1 {
                    result.push('\n');
                }
            } else {
                blank_run = 0;
                result.push_str(line);
                result.push('\n');
            }
        }
        result
    };

    re_blanks.trim().to_string()
}

/// Recursive text extraction from an `ElementRef`, adding newlines at block boundaries.
fn collect_text(node: scraper::ElementRef, out: &mut String) {
    use scraper::node::Node;

    for child in node.children() {
        match child.value() {
            Node::Text(t) => {
                out.push_str(&t.text);
            }
            Node::Element(el) => {
                let tag = el.name().to_lowercase();
                let child_ref = scraper::ElementRef::wrap(child).unwrap();

                // Insert a newline before block-level elements.
                let is_block = matches!(
                    tag.as_str(),
                    "div" | "p" | "br" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
                        | "ul" | "ol" | "li" | "tr" | "blockquote" | "pre" | "hr"
                        | "en-note"
                );

                let is_li = tag == "li";

                if is_block {
                    if !out.ends_with('\n') {
                        out.push('\n');
                    }
                }
                if is_li {
                    out.push_str("• ");
                }

                collect_text(child_ref, out);

                if is_block {
                    if !out.ends_with('\n') {
                        out.push('\n');
                    }
                }
                if tag == "br" {
                    out.push('\n');
                }
            }
            _ => {}
        }
    }
}

/// Parse Evernote's date format: `YYYYMMDDTHHmmssZ`  (always UTC)
fn parse_enex_date(s: &str) -> Option<DateTime<Utc>> {
    // Standard format: 20230115T143022Z
    NaiveDateTime::parse_from_str(s, "%Y%m%dT%H%M%SZ")
        .ok()
        .map(|ndt| ndt.and_utc())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_ENEX: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE en-export SYSTEM "http://xml.evernote.com/pub/evernote-export3.dtd">
<en-export export-date="20240101T000000Z" application="Evernote" version="10.0">
  <note>
    <title>My First Note</title>
    <content><![CDATA[<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE en-note SYSTEM "http://xml.evernote.com/pub/enml2.dtd">
<en-note>
  <div>Hello, <b>world</b>!</div>
  <ul>
    <li>Item one</li>
    <li>Item two</li>
  </ul>
</en-note>]]></content>
    <created>20230115T143022Z</created>
    <updated>20230116T090000Z</updated>
    <tag>rust</tag>
    <tag>testing</tag>
    <note-attributes>
      <author>Alice</author>
      <source-url>https://example.com</source-url>
    </note-attributes>
  </note>
</en-export>"#;

    #[test]
    fn test_parse_sample() {
        let notes = parse_bytes(SAMPLE_ENEX.as_bytes()).expect("parse failed");
        assert_eq!(notes.len(), 1);
        let n = &notes[0];
        assert_eq!(n.title, "My First Note");
        assert!(n.content.contains("Hello"));
        assert!(n.content.contains("world"));
        assert!(n.content.contains("Item one"));
        assert_eq!(n.tags, vec!["rust", "testing"]);
        assert_eq!(n.author.as_deref(), Some("Alice"));
        assert_eq!(n.source_url.as_deref(), Some("https://example.com"));
        assert!(n.created_at.is_some());
        assert!(n.updated_at.is_some());
    }

    #[test]
    fn test_date_parsing() {
        let dt = parse_enex_date("20230115T143022Z").unwrap();
        assert_eq!(dt.year(), 2023);
        assert_eq!(dt.month(), 1);
        assert_eq!(dt.day(), 15);
    }
}
