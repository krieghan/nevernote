//! REST API layer — all handlers return JSON.
//!
//! Routes:
//!   GET    /api/notebooks
//!   POST   /api/notebooks
//!   DELETE /api/notebooks/:name
//!
//!   GET    /api/notebooks/:name/notes
//!   POST   /api/notebooks/:name/notes
//!
//!   GET    /api/notes/:id
//!   PATCH  /api/notes/:id
//!   DELETE /api/notes/:id
//!   POST   /api/notes/:id/tags
//!   DELETE /api/notes/:id/tags/:tag
//!
//!   GET    /api/tags
//!   DELETE /api/tags/:name
//!
//!   GET    /api/search?q=…&tags=a,b&notebook=…

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Json, Response},
    routing::{delete, get, patch, post},
    Router,
};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use std::sync::Arc;
use uuid::Uuid;

use crate::db;

// ── App state ────────────────────────────────────────────────────────────────

#[derive(Clone)]
pub struct AppState {
    pub pool: Arc<PgPool>,
}

// ── Error type ───────────────────────────────────────────────────────────────

struct ApiError(anyhow::Error);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = serde_json::json!({ "error": self.0.to_string() });
        (StatusCode::INTERNAL_SERVER_ERROR, Json(body)).into_response()
    }
}

impl<E: Into<anyhow::Error>> From<E> for ApiError {
    fn from(e: E) -> Self {
        ApiError(e.into())
    }
}

type ApiResult<T> = Result<T, ApiError>;

// ── Router ───────────────────────────────────────────────────────────────────

pub fn router(pool: PgPool) -> Router {
    let state = AppState { pool: Arc::new(pool) };

    Router::new()
        // Notebooks
        .route("/api/notebooks",             get(list_notebooks).post(create_notebook))
        .route("/api/notebooks/:name",       delete(delete_notebook))
        .route("/api/notebooks/:name/notes", get(list_notes).post(create_note))
        // Notes
        .route("/api/notes/:id",             get(get_note).patch(update_note).delete(delete_note))
        .route("/api/notes/:id/tags",        post(add_tags))
        .route("/api/notes/:id/tags/:tag",   delete(remove_tag))
        // Tags
        .route("/api/tags",                  get(list_tags))
        .route("/api/tags/:name",            delete(delete_tag))
        // Search
        .route("/api/search",                get(search))
        .with_state(state)
}

// ── Notebooks ────────────────────────────────────────────────────────────────

async fn list_notebooks(State(s): State<AppState>) -> ApiResult<impl IntoResponse> {
    let notebooks = db::list_notebooks(&s.pool).await?;
    Ok(Json(notebooks))
}

#[derive(Deserialize)]
struct CreateNotebookBody {
    name:        String,
    description: Option<String>,
    stack:       Option<String>,
}

async fn create_notebook(
    State(s): State<AppState>,
    Json(body): Json<CreateNotebookBody>,
) -> ApiResult<impl IntoResponse> {
    let nb = db::create_notebook(&s.pool, &body.name, body.description.as_deref(), body.stack.as_deref()).await?;
    Ok((StatusCode::CREATED, Json(nb)))
}

async fn delete_notebook(
    State(s): State<AppState>,
    Path(name): Path<String>,
) -> ApiResult<impl IntoResponse> {
    db::delete_notebook(&s.pool, &name).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ── Notes ─────────────────────────────────────────────────────────────────────

async fn list_notes(
    State(s): State<AppState>,
    Path(notebook): Path<String>,
) -> ApiResult<impl IntoResponse> {
    let notes = db::list_notes_in_notebook(&s.pool, &notebook).await?;
    Ok(Json(notes))
}

#[derive(Deserialize)]
struct CreateNoteBody {
    title:   String,
    content: Option<String>,
    tags:    Option<Vec<String>>,
}

async fn create_note(
    State(s): State<AppState>,
    Path(notebook): Path<String>,
    Json(body): Json<CreateNoteBody>,
) -> ApiResult<impl IntoResponse> {
    let content = body.content.unwrap_or_default();
    let note = db::create_note(&s.pool, &notebook, &body.title, &content).await?;
    if let Some(tags) = body.tags {
        if !tags.is_empty() {
            db::add_tags_to_note(&s.pool, note.id, &tags).await?;
        }
    }
    Ok((StatusCode::CREATED, Json(note)))
}

async fn get_note(
    State(s): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<impl IntoResponse> {
    let note = db::get_note_by_id(&s.pool, id).await?;
    let tags = note_tags(&s.pool, id).await?;
    // Fetch notebook name
    let notebook_name: String = sqlx::query_scalar!(
        "SELECT name FROM notebooks WHERE id = $1", note.notebook_id
    )
    .fetch_one(s.pool.as_ref())
    .await?;

    #[derive(Serialize)]
    struct NoteDetail {
        id:            Uuid,
        notebook_name: String,
        title:         String,
        content:       String,
        is_pinned:     bool,
        created_at:    chrono::DateTime<chrono::Utc>,
        updated_at:    chrono::DateTime<chrono::Utc>,
        tags:          Vec<String>,
    }

    Ok(Json(NoteDetail {
        id:            note.id,
        notebook_name,
        title:         note.title,
        content:       note.content,
        is_pinned:     note.is_pinned,
        created_at:    note.created_at,
        updated_at:    note.updated_at,
        tags:          tags.into_iter().map(|t| t.name).collect(),
    }))
}

#[derive(Deserialize)]
struct UpdateNoteBody {
    title:     Option<String>,
    content:   Option<String>,
    is_pinned: Option<bool>,
}

async fn update_note(
    State(s): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<UpdateNoteBody>,
) -> ApiResult<impl IntoResponse> {
    let note = db::update_note(
        &s.pool,
        id,
        body.title.as_deref(),
        body.content.as_deref(),
        body.is_pinned,
    )
    .await?;
    Ok(Json(note))
}

async fn delete_note(
    State(s): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<impl IntoResponse> {
    db::delete_note(&s.pool, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct TagsBody {
    tags: Vec<String>,
}

async fn add_tags(
    State(s): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<TagsBody>,
) -> ApiResult<impl IntoResponse> {
    db::add_tags_to_note(&s.pool, id, &body.tags).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_tag(
    State(s): State<AppState>,
    Path((id, tag)): Path<(Uuid, String)>,
) -> ApiResult<impl IntoResponse> {
    db::remove_tags_from_note(&s.pool, id, &[tag]).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ── Tags ──────────────────────────────────────────────────────────────────────

async fn list_tags(State(s): State<AppState>) -> ApiResult<impl IntoResponse> {
    #[derive(Serialize)]
    struct TagRow { name: String, note_count: i64 }

    let tags = db::list_tags(&s.pool).await?;
    let out: Vec<TagRow> = tags
        .into_iter()
        .map(|(t, count)| TagRow { name: t.name, note_count: count })
        .collect();
    Ok(Json(out))
}

async fn delete_tag(
    State(s): State<AppState>,
    Path(name): Path<String>,
) -> ApiResult<impl IntoResponse> {
    db::delete_tag(&s.pool, &name).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ── Search ────────────────────────────────────────────────────────────────────

#[derive(Deserialize)]
struct SearchQuery {
    q:        Option<String>,
    tags:     Option<String>,   // comma-separated
    notebook: Option<String>,
}

async fn search(
    State(s): State<AppState>,
    Query(params): Query<SearchQuery>,
) -> ApiResult<impl IntoResponse> {
    let tags: Vec<String> = params
        .tags
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect();

    let results = db::search_notes(
        &s.pool,
        params.q.as_deref(),
        &tags,
        params.notebook.as_deref(),
    )
    .await?;
    Ok(Json(results))
}

// ── Helpers ───────────────────────────────────────────────────────────────────

async fn note_tags(pool: &PgPool, note_id: Uuid) -> anyhow::Result<Vec<crate::models::Tag>> {
    let tags = sqlx::query_as!(
        crate::models::Tag,
        r#"SELECT t.* FROM tags t
           JOIN note_tags nt ON nt.tag_id = t.id
           WHERE nt.note_id = $1 ORDER BY t.name"#,
        note_id,
    )
    .fetch_all(pool)
    .await?;
    Ok(tags)
}
