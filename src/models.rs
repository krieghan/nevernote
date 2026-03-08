use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct User {
    pub id:            Uuid,
    pub email:         String,
    #[serde(skip_serializing)]
    #[allow(dead_code)]
    pub password_hash: Option<String>,
    pub display_name:  Option<String>,
    #[serde(skip_serializing)]
    #[allow(dead_code)]
    pub google_id:     Option<String>,
    pub avatar_url:    Option<String>,
    pub created_at:    DateTime<Utc>,
    pub updated_at:    DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct Notebook {
    pub id:          Uuid,
    pub name:        String,
    pub description: Option<String>,
    pub stack:       Option<String>,
    pub created_at:  DateTime<Utc>,
    pub updated_at:  DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct Note {
    pub id:          Uuid,
    pub notebook_id: Uuid,
    pub title:       String,
    pub content:     String,
    pub is_pinned:   bool,
    pub created_at:  DateTime<Utc>,
    pub updated_at:  DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct Tag {
    pub id:         Uuid,
    pub name:       String,
    pub created_at: DateTime<Utc>,
}

/// Enriched note row returned from search queries
#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct NoteWithMeta {
    pub id:              Uuid,
    pub title:           String,
    pub notebook_name:   String,
    pub is_pinned:       bool,
    pub updated_at:      DateTime<Utc>,
    pub tags:            Option<String>,   // comma-separated tag names from agg
    pub content_preview: Option<String>,
}
