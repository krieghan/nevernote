//! REST API layer — all handlers return JSON.

use axum::{
    async_trait,
    body::Body,
    extract::{FromRequestParts, Multipart, Path, Query, State},
    http::{header, request::Parts, StatusCode},
    response::{IntoResponse, Json, Redirect, Response},
    routing::{delete, get, post},
    Router,
};
use std::io::Write as _;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgPool;
use std::sync::Arc;
use uuid::Uuid;

use crate::{auth, db};
use crate::error::NevernoteError;

// ── App state ────────────────────────────────────────────────────────────────

#[derive(Clone)]
pub struct AppState {
    pub pool:                  Arc<PgPool>,
    pub jwt_secret:            Arc<String>,
    pub google_client_id:      Arc<String>,
    pub google_client_secret:  Arc<String>,
    pub base_url:              Arc<String>,
    pub http:                  reqwest::Client,
}

// ── Authenticated user extractor ─────────────────────────────────────────────

pub struct AuthUser {
    pub user_id: Uuid,
}

#[async_trait]
impl FromRequestParts<AppState> for AuthUser {
    type Rejection = (StatusCode, Json<serde_json::Value>);

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = parts
            .headers
            .get("Authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.strip_prefix("Bearer "))
            .ok_or_else(|| {
                (StatusCode::UNAUTHORIZED, Json(json!({"error": "missing auth token"})))
            })?;

        let user_id = auth::decode_token(token, &state.jwt_secret).map_err(|_| {
            (StatusCode::UNAUTHORIZED, Json(json!({"error": "invalid or expired token"})))
        })?;

        Ok(AuthUser { user_id })
    }
}

// ── Error type ───────────────────────────────────────────────────────────────

struct ApiError(anyhow::Error);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        if let Some(ne) = self.0.downcast_ref::<NevernoteError>() {
            let (status, msg) = match ne {
                NevernoteError::NotebookNotFound(n) =>
                    (StatusCode::NOT_FOUND, format!("Notebook not found: {n}")),
                NevernoteError::NoteNotFound(n) =>
                    (StatusCode::NOT_FOUND, format!("Note not found: {n}")),
                NevernoteError::TagNotFound(n) =>
                    (StatusCode::NOT_FOUND, format!("Tag not found: {n}")),
                NevernoteError::NotebookAlreadyExists(n) =>
                    (StatusCode::CONFLICT, format!("A notebook named '{n}' already exists")),
                NevernoteError::UserNotFound(_) =>
                    (StatusCode::NOT_FOUND, "User not found".to_string()),
                NevernoteError::Forbidden =>
                    (StatusCode::FORBIDDEN, "Access denied".to_string()),
                NevernoteError::Database(e) =>
                    (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
            };
            return (status, Json(json!({"error": msg}))).into_response();
        }
        (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": self.0.to_string()}))).into_response()
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self { ApiError(e) }
}

impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> Self { ApiError(anyhow::Error::from(e)) }
}

type ApiResult<T> = Result<T, ApiError>;

// ── Router ───────────────────────────────────────────────────────────────────

pub fn router(pool: PgPool, jwt_secret: String, google_client_id: String, google_client_secret: String, base_url: String) -> Router {
    let state = AppState {
        pool:                 Arc::new(pool),
        jwt_secret:           Arc::new(jwt_secret),
        google_client_id:     Arc::new(google_client_id),
        google_client_secret: Arc::new(google_client_secret),
        base_url:             Arc::new(base_url),
        http:                 reqwest::Client::new(),
    };

    Router::new()
        // Auth (no token required for these)
        .route("/api/auth/guest",              post(create_guest_session))
        .route("/api/auth/google",             get(google_auth))
        .route("/api/auth/callback/google",    get(google_callback))
        .route("/api/auth/me",                 get(me))
        // Notebooks
        .route("/api/notebooks",             get(list_notebooks).post(create_notebook))
        .route("/api/notebooks/:name",       delete(delete_notebook).patch(rename_notebook))
        .route("/api/notebooks/:name/notes", get(list_notes).post(create_note))
        // Notes
        .route("/api/notes/:id",             get(get_note).patch(update_note).delete(delete_note))
        .route("/api/notes/:id/move",        post(move_note))
        .route("/api/notes/:id/tags",        post(add_tags))
        .route("/api/notes/:id/tags/:tag",   delete(remove_tag))
        // Tags
        .route("/api/tags",       get(list_tags))
        .route("/api/tags/:name", delete(delete_tag))
        // Search
        .route("/api/search", get(search))
        // Import / Export
        .route("/api/import", post(import_enex))
        .route("/api/export", post(export_enex))
        // Sharing
        .route("/api/notebooks/:name/shares",      get(list_shares).post(add_share))
        .route("/api/notebooks/:name/shares/:uid", delete(remove_share).patch(update_share))
        .route("/api/shared",                      get(list_shared))
        .route("/api/shared/:id/notes",            get(list_shared_notes).post(create_shared_note))
        .with_state(state)
}

// ── Google OAuth ──────────────────────────────────────────────────────────────

async fn create_guest_session(State(s): State<AppState>) -> ApiResult<impl IntoResponse> {
    let user  = db::create_guest_user(&s.pool).await?;
    let token = auth::create_token(user.id, &s.jwt_secret).map_err(anyhow::Error::from)?;
    Ok(Json(json!({ "token": token })))
}

#[derive(Deserialize)]
struct GoogleAuthQuery { guest_token: Option<String> }

/// Step 1: redirect the browser to Google's consent screen.
async fn google_auth(
    State(s): State<AppState>,
    Query(params): Query<GoogleAuthQuery>,
) -> impl IntoResponse {
    // If the user has a guest session, embed their ID in the state so we can
    // migrate their data after they sign in.
    let guest_id = params.guest_token
        .as_deref()
        .and_then(|t| auth::decode_token(t, &s.jwt_secret).ok());

    let state_token = auth::create_state_token(&s.jwt_secret, guest_id)
        .expect("state token creation should not fail");

    let redirect_uri = format!("{}/api/auth/callback/google", s.base_url);

    let auth_url = reqwest::Url::parse_with_params(
        "https://accounts.google.com/o/oauth2/v2/auth",
        &[
            ("client_id",     s.google_client_id.as_str()),
            ("redirect_uri",  redirect_uri.as_str()),
            ("response_type", "code"),
            ("scope",         "email profile"),
            ("state",         state_token.as_str()),
            ("access_type",   "online"),
        ],
    )
    .expect("Google auth URL construction should not fail");

    Redirect::to(auth_url.as_str())
}

#[derive(Deserialize)]
struct GoogleCallbackParams {
    code:  Option<String>,
    state: Option<String>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct GoogleUserInfo {
    sub:     String,
    email:   String,
    name:    Option<String>,
    picture: Option<String>,
}

/// Step 2: Google redirects here with an auth code. Exchange it, upsert the
/// user, and redirect the browser back to the SPA with a session JWT.
async fn google_callback(
    State(s): State<AppState>,
    Query(params): Query<GoogleCallbackParams>,
) -> Response {
    // Surface any error Google returned (e.g. user denied access).
    if let Some(err) = params.error {
        let url = reqwest::Url::parse_with_params(
            &format!("{}/", s.base_url),
            &[("auth_error", err.as_str())],
        )
        .unwrap_or_else(|_| reqwest::Url::parse(&format!("{}/", s.base_url)).unwrap());
        return Redirect::to(url.as_str()).into_response();
    }

    let (code, state_token) = match (params.code, params.state) {
        (Some(c), Some(s)) => (c, s),
        _ => return (StatusCode::BAD_REQUEST, "Missing code or state").into_response(),
    };

    // Verify the CSRF state token and extract any embedded guest user ID.
    let guest_id = match auth::verify_state_token(&state_token, &s.jwt_secret) {
        Ok(g)  => g,
        Err(_) => return (StatusCode::BAD_REQUEST, "Invalid or expired state parameter").into_response(),
    };

    // Exchange the authorization code for an access token.
    let redirect_uri = format!("{}/api/auth/callback/google", s.base_url);
    let token_resp: serde_json::Value = match s.http
        .post("https://oauth2.googleapis.com/token")
        .form(&[
            ("code",          code.as_str()),
            ("client_id",     s.google_client_id.as_str()),
            ("client_secret", s.google_client_secret.as_str()),
            ("redirect_uri",  redirect_uri.as_str()),
            ("grant_type",    "authorization_code"),
        ])
        .send()
        .await
    {
        Ok(r)  => match r.json().await {
            Ok(v)  => v,
            Err(e) => return (StatusCode::BAD_GATEWAY, format!("Token parse failed: {e}")).into_response(),
        },
        Err(e) => return (StatusCode::BAD_GATEWAY, format!("Token exchange failed: {e}")).into_response(),
    };

    let access_token = match token_resp["access_token"].as_str() {
        Some(t) => t.to_string(),
        None => return (StatusCode::BAD_GATEWAY, format!("No access_token in Google response: {token_resp}")).into_response(),
    };

    // Fetch the user's profile from Google.
    let userinfo: GoogleUserInfo = match s.http
        .get("https://www.googleapis.com/oauth2/v3/userinfo")
        .bearer_auth(&access_token)
        .send()
        .await
    {
        Ok(r)  => match r.json().await {
            Ok(u)  => u,
            Err(e) => return (StatusCode::BAD_GATEWAY, format!("Userinfo parse failed: {e}")).into_response(),
        },
        Err(e) => return (StatusCode::BAD_GATEWAY, format!("Userinfo fetch failed: {e}")).into_response(),
    };

    // Create or update the user in our database.
    let user = match db::upsert_google_user(
        &s.pool,
        &userinfo.sub,
        &userinfo.email,
        userinfo.name.as_deref(),
        userinfo.picture.as_deref(),
    ).await {
        Ok(u) => u,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    };

    // Migrate any guest data to this account (best-effort — don't fail sign-in if it errors).
    if let Some(gid) = guest_id {
        let _ = db::migrate_guest_to_user(&s.pool, gid, user.id).await;
    }

    // Issue a session JWT and send it to the SPA via a redirect.
    let session_token = match auth::create_token(user.id, &s.jwt_secret) {
        Ok(t) => t,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    };

    let destination = format!("{}/?token={}", s.base_url, session_token);
    Redirect::to(&destination).into_response()
}

async fn me(
    State(s): State<AppState>,
    user: AuthUser,
) -> ApiResult<impl IntoResponse> {
    let u = db::get_user_by_id(&s.pool, user.user_id).await?;
    Ok(Json(u))
}

// ── Notebooks ────────────────────────────────────────────────────────────────

async fn list_notebooks(
    State(s): State<AppState>,
    user: AuthUser,
) -> ApiResult<impl IntoResponse> {
    let notebooks = db::list_notebooks(&s.pool, user.user_id).await?;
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
    user: AuthUser,
    Json(body): Json<CreateNotebookBody>,
) -> ApiResult<impl IntoResponse> {
    let nb = db::create_notebook(
        &s.pool, user.user_id, &body.name,
        body.description.as_deref(),
        body.stack.as_deref(),
    ).await?;
    Ok((StatusCode::CREATED, Json(nb)))
}

#[derive(Deserialize)]
struct RenameNotebookBody { name: String }

async fn rename_notebook(
    State(s): State<AppState>,
    user: AuthUser,
    Path(old_name): Path<String>,
    Json(body): Json<RenameNotebookBody>,
) -> ApiResult<impl IntoResponse> {
    let nb = db::rename_notebook(&s.pool, user.user_id, &old_name, &body.name).await?;
    Ok(Json(nb))
}

async fn delete_notebook(
    State(s): State<AppState>,
    user: AuthUser,
    Path(name): Path<String>,
) -> ApiResult<impl IntoResponse> {
    db::delete_notebook(&s.pool, user.user_id, &name).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ── Notes ─────────────────────────────────────────────────────────────────────

async fn list_notes(
    State(s): State<AppState>,
    user: AuthUser,
    Path(notebook): Path<String>,
) -> ApiResult<impl IntoResponse> {
    let notes = db::list_notes_in_notebook(&s.pool, user.user_id, &notebook).await?;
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
    user: AuthUser,
    Path(notebook): Path<String>,
    Json(body): Json<CreateNoteBody>,
) -> ApiResult<impl IntoResponse> {
    let content = body.content.unwrap_or_default();
    let note = db::create_note(&s.pool, user.user_id, &notebook, &body.title, &content).await?;
    if let Some(tags) = body.tags {
        if !tags.is_empty() {
            db::add_tags_to_note(&s.pool, user.user_id, note.id, &tags).await?;
        }
    }
    Ok((StatusCode::CREATED, Json(note)))
}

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

async fn get_note(
    State(s): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<impl IntoResponse> {
    db::assert_note_readable(&s.pool, user.user_id, id).await?;
    let note = db::get_note_unrestricted(&s.pool, id).await?;
    let tags = note_tags(&s.pool, id).await?;
    let notebook_name: String = sqlx::query_scalar!(
        "SELECT name FROM notebooks WHERE id = $1", note.notebook_id
    )
    .fetch_one(s.pool.as_ref())
    .await?;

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
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<UpdateNoteBody>,
) -> ApiResult<impl IntoResponse> {
    db::assert_note_editable(&s.pool, user.user_id, id).await?;
    let note = db::update_note_unrestricted(
        &s.pool, id,
        body.title.as_deref(),
        body.content.as_deref(),
        body.is_pinned,
    ).await?;
    Ok(Json(note))
}

#[derive(Deserialize)]
struct MoveNoteBody { notebook: String }

async fn move_note(
    State(s): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<MoveNoteBody>,
) -> ApiResult<impl IntoResponse> {
    let note = db::move_note(&s.pool, user.user_id, id, &body.notebook).await?;
    Ok(Json(note))
}

async fn delete_note(
    State(s): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<impl IntoResponse> {
    db::assert_note_editable(&s.pool, user.user_id, id).await?;
    db::delete_note_unrestricted(&s.pool, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct TagsBody {
    tags: Vec<String>,
}

async fn add_tags(
    State(s): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<TagsBody>,
) -> ApiResult<impl IntoResponse> {
    db::add_tags_to_note(&s.pool, user.user_id, id, &body.tags).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_tag(
    State(s): State<AppState>,
    user: AuthUser,
    Path((id, tag)): Path<(Uuid, String)>,
) -> ApiResult<impl IntoResponse> {
    db::remove_tags_from_note(&s.pool, user.user_id, id, &[tag]).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ── Tags ──────────────────────────────────────────────────────────────────────

async fn list_tags(
    State(s): State<AppState>,
    user: AuthUser,
) -> ApiResult<impl IntoResponse> {
    #[derive(Serialize)]
    struct TagRow { name: String, note_count: i64 }

    let tags = db::list_tags(&s.pool, user.user_id).await?;
    let out: Vec<TagRow> = tags
        .into_iter()
        .map(|(t, count)| TagRow { name: t.name, note_count: count })
        .collect();
    Ok(Json(out))
}

async fn delete_tag(
    State(s): State<AppState>,
    user: AuthUser,
    Path(name): Path<String>,
) -> ApiResult<impl IntoResponse> {
    db::delete_tag(&s.pool, user.user_id, &name).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ── Search ────────────────────────────────────────────────────────────────────

#[derive(Deserialize)]
struct SearchQuery {
    q:        Option<String>,
    tags:     Option<String>,
    notebook: Option<String>,
}

async fn search(
    State(s): State<AppState>,
    user: AuthUser,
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
        user.user_id,
        params.q.as_deref(),
        &tags,
        params.notebook.as_deref(),
    ).await?;
    Ok(Json(results))
}

// ── Import ────────────────────────────────────────────────────────────────────

async fn import_enex(
    State(s): State<AppState>,
    user: AuthUser,
    mut multipart: Multipart,
) -> ApiResult<impl IntoResponse> {
    let mut file_bytes:      Option<Vec<u8>> = None;
    let mut notebook_name:   Option<String>  = None;
    let mut skip_duplicates: bool            = false;

    while let Some(field) = multipart.next_field().await.map_err(anyhow::Error::from)? {
        match field.name() {
            Some("file")             => { file_bytes    = Some(field.bytes().await.map_err(anyhow::Error::from)?.to_vec()); }
            Some("notebook")         => { notebook_name = Some(field.text().await.map_err(anyhow::Error::from)?); }
            Some("skip_duplicates")  => { skip_duplicates = field.text().await.map_err(anyhow::Error::from)? == "true"; }
            _ => {}
        }
    }

    let bytes    = file_bytes.ok_or_else(|| ApiError(anyhow::anyhow!("no file uploaded")))?;
    let notebook = notebook_name.filter(|s| !s.is_empty()).unwrap_or_else(|| "Imported".to_string());

    let notes = crate::enex::parse_bytes(&bytes).map_err(anyhow::Error::from)?;

    // Ensure the notebook exists, creating it if necessary.
    let nb = match db::get_notebook_by_name(&s.pool, user.user_id, &notebook).await {
        Ok(nb) => nb,
        Err(_) => db::create_notebook(&s.pool, user.user_id, &notebook, None, None).await?,
    };

    let mut imported = 0u32;
    let mut skipped  = 0u32;
    let mut errors   = 0u32;

    for note in notes {
        let title = if note.title.is_empty() { "(Untitled)".to_string() } else { note.title };

        if skip_duplicates {
            let exists: bool = sqlx::query_scalar!(
                r#"SELECT EXISTS(SELECT 1 FROM notes WHERE notebook_id = $1 AND title = $2) AS "exists!""#,
                nb.id,
                title,
            )
            .fetch_one(s.pool.as_ref())
            .await?;
            if exists { skipped += 1; continue; }
        }

        let content = note.content.trim().to_string();
        let created_note = match db::create_note(&s.pool, user.user_id, &notebook, &title, &content).await {
            Ok(n)  => n,
            Err(_) => { errors += 1; continue; }
        };

        if note.created_at.is_some() || note.updated_at.is_some() {
            let _ = sqlx::query!(
                "UPDATE notes SET created_at = COALESCE($1, created_at), updated_at = COALESCE($2, updated_at) WHERE id = $3",
                note.created_at, note.updated_at, created_note.id,
            )
            .execute(s.pool.as_ref())
            .await;
        }

        if !note.tags.is_empty() {
            let _ = db::add_tags_to_note(&s.pool, user.user_id, created_note.id, &note.tags).await;
        }

        let mut meta_lines = vec![];
        if let Some(ref author) = note.author    { meta_lines.push(format!("Author: {author}")); }
        if let Some(ref url)    = note.source_url { meta_lines.push(format!("Source: {url}")); }
        if !meta_lines.is_empty() {
            let enriched = format!("{}\n{}\n\n{}", meta_lines.join("\n"), "─".repeat(40), content);
            let _ = sqlx::query!("UPDATE notes SET content = $1 WHERE id = $2", enriched, created_note.id)
                .execute(s.pool.as_ref())
                .await;
        }

        imported += 1;
    }

    #[derive(Serialize)]
    struct ImportResult { imported: u32, skipped: u32, errors: u32, notebook: String }
    Ok(Json(ImportResult { imported, skipped, errors, notebook }))
}

// ── Export ────────────────────────────────────────────────────────────────────

#[derive(Deserialize)]
struct ExportBody { notebooks: Vec<String> }

async fn export_enex(
    State(s): State<AppState>,
    user: AuthUser,
    Json(body): Json<ExportBody>,
) -> ApiResult<Response> {
    if body.notebooks.is_empty() {
        return Err(ApiError(anyhow::anyhow!("no notebooks specified")));
    }

    if body.notebooks.len() == 1 {
        let name  = &body.notebooks[0];
        let notes = db::get_notes_for_export(&s.pool, user.user_id, name).await?;
        let enex  = crate::export::notes_to_enex(&notes);
        let fname = format!("{}.enex", safe_filename(name));
        Ok(Response::builder()
            .header(header::CONTENT_TYPE, "application/xml; charset=utf-8")
            .header(header::CONTENT_DISPOSITION, format!("attachment; filename=\"{fname}\""))
            .body(Body::from(enex))
            .unwrap())
    } else {
        let mut buf = std::io::Cursor::new(Vec::<u8>::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);

            for name in &body.notebooks {
                let notes = db::get_notes_for_export(&s.pool, user.user_id, name).await?;
                let enex  = crate::export::notes_to_enex(&notes);
                let fname = format!("{}.enex", safe_filename(name));
                zip.start_file(fname, opts).map_err(anyhow::Error::from)?;
                zip.write_all(enex.as_bytes()).map_err(anyhow::Error::from)?;
            }
            zip.finish().map_err(anyhow::Error::from)?;
        }
        Ok(Response::builder()
            .header(header::CONTENT_TYPE, "application/zip")
            .header(header::CONTENT_DISPOSITION, "attachment; filename=\"nevernote-export.zip\"")
            .body(Body::from(buf.into_inner()))
            .unwrap())
    }
}

fn safe_filename(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect()
}

// ── Sharing ───────────────────────────────────────────────────────────────────

async fn list_shared(
    State(s): State<AppState>,
    user: AuthUser,
) -> ApiResult<impl IntoResponse> {
    let shared = db::list_shared_with_me(&s.pool, user.user_id).await?;
    Ok(Json(shared))
}

async fn list_shared_notes(
    State(s): State<AppState>,
    user: AuthUser,
    Path(notebook_id): Path<Uuid>,
) -> ApiResult<impl IntoResponse> {
    let perm = db::get_notebook_share_permission(&s.pool, notebook_id, user.user_id).await?;
    if perm.is_none() {
        return Err(ApiError(anyhow::Error::from(NevernoteError::Forbidden)));
    }
    let notes = db::list_notes_by_notebook_id(&s.pool, notebook_id).await?;
    Ok(Json(notes))
}

async fn create_shared_note(
    State(s): State<AppState>,
    user: AuthUser,
    Path(notebook_id): Path<Uuid>,
    Json(body): Json<CreateNoteBody>,
) -> ApiResult<impl IntoResponse> {
    let perm = db::get_notebook_share_permission(&s.pool, notebook_id, user.user_id).await?;
    if perm.as_deref() != Some("edit") {
        return Err(ApiError(anyhow::Error::from(NevernoteError::Forbidden)));
    }
    let content = body.content.unwrap_or_default();
    let note = db::create_note_by_notebook_id(&s.pool, notebook_id, &body.title, &content).await?;
    Ok((StatusCode::CREATED, Json(note)))
}

async fn list_shares(
    State(s): State<AppState>,
    user: AuthUser,
    Path(notebook_name): Path<String>,
) -> ApiResult<impl IntoResponse> {
    let shares = db::list_notebook_shares(&s.pool, user.user_id, &notebook_name).await?;
    Ok(Json(shares))
}

#[derive(Deserialize)]
struct AddShareBody { email: String, permission: String }

async fn add_share(
    State(s): State<AppState>,
    user: AuthUser,
    Path(notebook_name): Path<String>,
    Json(body): Json<AddShareBody>,
) -> ApiResult<impl IntoResponse> {
    if body.permission != "read" && body.permission != "edit" {
        return Err(ApiError(anyhow::anyhow!("permission must be 'read' or 'edit'")));
    }
    let target = db::find_user_by_email_public(&s.pool, &body.email)
        .await?
        .ok_or_else(|| ApiError(anyhow::anyhow!("no account found for {}", body.email)))?;
    db::share_notebook(&s.pool, user.user_id, &notebook_name, target.id, &body.permission).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct UpdateShareBody { permission: String }

async fn update_share(
    State(s): State<AppState>,
    user: AuthUser,
    Path((notebook_name, uid)): Path<(String, Uuid)>,
    Json(body): Json<UpdateShareBody>,
) -> ApiResult<impl IntoResponse> {
    if body.permission != "read" && body.permission != "edit" {
        return Err(ApiError(anyhow::anyhow!("permission must be 'read' or 'edit'")));
    }
    db::share_notebook(&s.pool, user.user_id, &notebook_name, uid, &body.permission).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_share(
    State(s): State<AppState>,
    user: AuthUser,
    Path((notebook_name, uid)): Path<(String, Uuid)>,
) -> ApiResult<impl IntoResponse> {
    db::unshare_notebook(&s.pool, user.user_id, &notebook_name, uid).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ── Helpers ───────────────────────────────────────────────────────────────────

async fn note_tags(pool: &PgPool, note_id: Uuid) -> anyhow::Result<Vec<crate::models::Tag>> {
    let tags = sqlx::query_as!(
        crate::models::Tag,
        r#"SELECT t.id, t.name, t.created_at FROM tags t
           JOIN note_tags nt ON nt.tag_id = t.id
           WHERE nt.note_id = $1 ORDER BY t.name"#,
        note_id,
    )
    .fetch_all(pool)
    .await?;
    Ok(tags)
}
