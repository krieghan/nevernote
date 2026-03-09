//! ENEX export — generates Evernote-compatible XML from plain-text note data.

use chrono::{DateTime, Utc};

pub struct ExportNote {
    pub title:      String,
    pub content:    String,
    pub tags:       Vec<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Render a vec of notes as a complete ENEX document.
pub fn notes_to_enex(notes: &[ExportNote]) -> String {
    let now = Utc::now();
    let mut xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE en-export SYSTEM \"http://xml.evernote.com/pub/evernote-export3.dtd\">\n\
         <en-export export-date=\"{}\" application=\"Nevernote\" version=\"1.0\">\n",
        fmt_date(&now),
    );

    for note in notes {
        xml.push_str("  <note>\n");
        xml.push_str(&format!("    <title>{}</title>\n", escape(&note.title)));
        xml.push_str(&format!("    <created>{}</created>\n", fmt_date(&note.created_at)));
        xml.push_str(&format!("    <updated>{}</updated>\n", fmt_date(&note.updated_at)));
        for tag in &note.tags {
            xml.push_str(&format!("    <tag>{}</tag>\n", escape(tag)));
        }
        xml.push_str("    <content><![CDATA[");
        xml.push_str(&plain_to_enml(&note.content));
        xml.push_str("]]></content>\n");
        xml.push_str("  </note>\n");
    }

    xml.push_str("</en-export>");
    xml
}

/// Wrap plain text in a minimal ENML envelope, one `<div>` per line.
fn plain_to_enml(content: &str) -> String {
    let body: String = content
        .lines()
        .map(|line| {
            if line.is_empty() {
                "<div><br/></div>".to_string()
            } else {
                format!("<div>{}</div>", escape(line))
            }
        })
        .collect::<Vec<_>>()
        .join("\n");

    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE en-note SYSTEM \"http://xml.evernote.com/pub/enml2.dtd\">\n\
         <en-note>{}</en-note>",
        body
    )
}

fn fmt_date(dt: &DateTime<Utc>) -> String {
    dt.format("%Y%m%dT%H%M%SZ").to_string()
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
     .replace('<', "&lt;")
     .replace('>', "&gt;")
     .replace('"', "&quot;")
}
