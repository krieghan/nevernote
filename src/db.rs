use anyhow::Result;
use sqlx::PgPool;
use uuid::Uuid;

use crate::error::NevernoteError;
use crate::models::{Note, NoteWithMeta, Notebook, Tag};

// ─────────────────────────────────────────────────────────────────────────────
// Notebooks
// ─────────────────────────────────────────────────────────────────────────────

pub async fn create_notebook(
    pool: &PgPool,
    name: &str,
    description: Option<&str>,
    stack: Option<&str>,
) -> Result<Notebook> {
    let nb = sqlx::query_as!(
        Notebook,
        r#"
        INSERT INTO notebooks (name, description, stack)
        VALUES ($1, $2, $3)
        RETURNING *
        "#,
        name,
        description,
        stack,
    )
    .fetch_one(pool)
    .await
    .map_err(|e| match &e {
        sqlx::Error::Database(de) if de.constraint() == Some("notebooks_name_idx") => {
            NevernoteError::NotebookAlreadyExists(name.to_string()).into()
        }
        _ => anyhow::Error::from(e),
    })?;

    Ok(nb)
}

pub async fn list_notebooks(pool: &PgPool) -> Result<Vec<Notebook>> {
    let rows = sqlx::query_as!(
        Notebook,
        "SELECT * FROM notebooks ORDER BY stack NULLS LAST, name"
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn get_notebook_by_name(pool: &PgPool, name: &str) -> Result<Notebook> {
    sqlx::query_as!(Notebook, "SELECT * FROM notebooks WHERE name = $1", name)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| NevernoteError::NotebookNotFound(name.to_string()).into())
}

pub async fn rename_notebook(pool: &PgPool, old_name: &str, new_name: &str) -> Result<Notebook> {
    let nb = sqlx::query_as!(
        Notebook,
        "UPDATE notebooks SET name = $1 WHERE name = $2 RETURNING *",
        new_name,
        old_name,
    )
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| NevernoteError::NotebookNotFound(old_name.to_string()))?;
    Ok(nb)
}

pub async fn delete_notebook(pool: &PgPool, name: &str) -> Result<u64> {
    let res = sqlx::query!("DELETE FROM notebooks WHERE name = $1", name)
        .execute(pool)
        .await?;
    if res.rows_affected() == 0 {
        return Err(NevernoteError::NotebookNotFound(name.to_string()).into());
    }
    Ok(res.rows_affected())
}

// ─────────────────────────────────────────────────────────────────────────────
// Notes
// ─────────────────────────────────────────────────────────────────────────────

pub async fn create_note(
    pool: &PgPool,
    notebook_name: &str,
    title: &str,
    content: &str,
) -> Result<Note> {
    let nb = get_notebook_by_name(pool, notebook_name).await?;
    let note = sqlx::query_as!(
        Note,
        r#"
        INSERT INTO notes (notebook_id, title, content)
        VALUES ($1, $2, $3)
        RETURNING id, notebook_id, title, content, is_pinned, created_at, updated_at
        "#,
        nb.id,
        title,
        content,
    )
    .fetch_one(pool)
    .await?;
    Ok(note)
}

pub async fn list_notes_in_notebook(pool: &PgPool, notebook_name: &str) -> Result<Vec<NoteWithMeta>> {
    let rows = sqlx::query_as!(
        NoteWithMeta,
        r#"
        SELECT
            n.id,
            n.title,
            nb.name            AS notebook_name,
            n.is_pinned,
            n.updated_at,
            STRING_AGG(t.name, ', ' ORDER BY t.name) AS tags,
            LEFT(n.content, 120)                      AS content_preview
        FROM notes n
        JOIN notebooks nb ON nb.id = n.notebook_id
        LEFT JOIN note_tags nt ON nt.note_id = n.id
        LEFT JOIN tags t       ON t.id = nt.tag_id
        WHERE nb.name = $1
        GROUP BY n.id, nb.name
        ORDER BY n.is_pinned DESC, n.updated_at DESC
        "#,
        notebook_name,
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn get_note_by_id(pool: &PgPool, id: Uuid) -> Result<Note> {
    sqlx::query_as!(Note, "SELECT id, notebook_id, title, content, is_pinned, created_at, updated_at FROM notes WHERE id = $1", id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| NevernoteError::NoteNotFound(id.to_string()).into())
}

pub async fn update_note(
    pool: &PgPool,
    id: Uuid,
    title: Option<&str>,
    content: Option<&str>,
    is_pinned: Option<bool>,
) -> Result<Note> {
    let existing = get_note_by_id(pool, id).await?;
    let note = sqlx::query_as!(
        Note,
        r#"
        UPDATE notes
        SET title     = $1,
            content   = $2,
            is_pinned = $3
        WHERE id = $4
        RETURNING id, notebook_id, title, content, is_pinned, created_at, updated_at
        "#,
        title.unwrap_or(&existing.title),
        content.unwrap_or(&existing.content),
        is_pinned.unwrap_or(existing.is_pinned),
        id,
    )
    .fetch_one(pool)
    .await?;
    Ok(note)
}

pub async fn delete_note(pool: &PgPool, id: Uuid) -> Result<()> {
    let res = sqlx::query!("DELETE FROM notes WHERE id = $1", id)
        .execute(pool)
        .await?;
    if res.rows_affected() == 0 {
        return Err(NevernoteError::NoteNotFound(id.to_string()).into());
    }
    Ok(())
}

pub async fn move_note(pool: &PgPool, note_id: Uuid, target_notebook: &str) -> Result<Note> {
    let nb = get_notebook_by_name(pool, target_notebook).await?;
    let note = sqlx::query_as!(
        Note,
        "UPDATE notes SET notebook_id = $1 WHERE id = $2 RETURNING id, notebook_id, title, content, is_pinned, created_at, updated_at",
        nb.id,
        note_id,
    )
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| NevernoteError::NoteNotFound(note_id.to_string()))?;
    Ok(note)
}

// ─────────────────────────────────────────────────────────────────────────────
// Tags
// ─────────────────────────────────────────────────────────────────────────────

pub async fn get_or_create_tag(pool: &PgPool, name: &str) -> Result<Tag> {
    // Upsert: return existing or create new
    let tag = sqlx::query_as!(
        Tag,
        r#"
        INSERT INTO tags (name)
        VALUES ($1)
        ON CONFLICT (LOWER(name)) DO UPDATE SET name = EXCLUDED.name
        RETURNING *
        "#,
        name,
    )
    .fetch_one(pool)
    .await?;
    Ok(tag)
}

pub async fn list_tags(pool: &PgPool) -> Result<Vec<(Tag, i64)>> {
    let rows = sqlx::query!(
        r#"
        SELECT t.id, t.name, t.created_at, COUNT(nt.note_id) AS note_count
        FROM tags t
        LEFT JOIN note_tags nt ON nt.tag_id = t.id
        GROUP BY t.id
        ORDER BY note_count DESC, t.name
        "#
    )
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|r| {
            (
                Tag { id: r.id, name: r.name, created_at: r.created_at },
                r.note_count.unwrap_or(0),
            )
        })
        .collect())
}

pub async fn add_tags_to_note(pool: &PgPool, note_id: Uuid, tag_names: &[String]) -> Result<()> {
    for name in tag_names {
        let tag = get_or_create_tag(pool, name).await?;
        sqlx::query!(
            "INSERT INTO note_tags (note_id, tag_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
            note_id,
            tag.id,
        )
        .execute(pool)
        .await?;
    }
    Ok(())
}

pub async fn remove_tags_from_note(pool: &PgPool, note_id: Uuid, tag_names: &[String]) -> Result<()> {
    for name in tag_names {
        sqlx::query!(
            r#"
            DELETE FROM note_tags
            WHERE note_id = $1
              AND tag_id  = (SELECT id FROM tags WHERE LOWER(name) = LOWER($2))
            "#,
            note_id,
            name,
        )
        .execute(pool)
        .await?;
    }
    Ok(())
}

pub async fn delete_tag(pool: &PgPool, name: &str) -> Result<()> {
    let res = sqlx::query!("DELETE FROM tags WHERE LOWER(name) = LOWER($1)", name)
        .execute(pool)
        .await?;
    if res.rows_affected() == 0 {
        return Err(NevernoteError::TagNotFound(name.to_string()).into());
    }
    Ok(())
}

// ─────────────────────────────────────────────────────────────────────────────
// Search
// ─────────────────────────────────────────────────────────────────────────────

pub async fn search_notes(
    pool: &PgPool,
    query: Option<&str>,
    tags: &[String],
    notebook: Option<&str>,
) -> Result<Vec<NoteWithMeta>> {
    // We build the query dynamically but keep it safe via bind params.
    // sqlx requires static queries for compile-time checking, so we use query_as unchecked here.
    let rows = sqlx::query_as::<_, NoteWithMeta>(
        r#"
        SELECT
            n.id,
            n.title,
            nb.name                                   AS notebook_name,
            n.is_pinned,
            n.updated_at,
            STRING_AGG(t.name, ', ' ORDER BY t.name)  AS tags,
            ts_headline('english', n.content,
                        to_tsquery('english', COALESCE($1, '')),
                        'MaxWords=15, MinWords=5')     AS content_preview
        FROM notes n
        JOIN notebooks nb ON nb.id = n.notebook_id
        LEFT JOIN note_tags nt ON nt.note_id = n.id
        LEFT JOIN tags t       ON t.id = nt.tag_id
        WHERE
            ($1 IS NULL OR n.search_vector @@ websearch_to_tsquery('english', $1))
            AND ($2::text[] IS NULL OR EXISTS (
                    SELECT 1 FROM note_tags nt2
                    JOIN tags t2 ON t2.id = nt2.tag_id
                    WHERE nt2.note_id = n.id
                      AND LOWER(t2.name) = ANY(
                            SELECT LOWER(unnest($2::text[]))
                          )
                ))
            AND ($3 IS NULL OR nb.name = $3)
        GROUP BY n.id, nb.name
        ORDER BY
            CASE WHEN $1 IS NOT NULL
                 THEN ts_rank(n.search_vector, websearch_to_tsquery('english', $1))
                 ELSE 0 END DESC,
            n.is_pinned DESC,
            n.updated_at DESC
        "#,
    )
    .bind(query)
    .bind(if tags.is_empty() { None } else { Some(tags) })
    .bind(notebook)
    .fetch_all(pool)
    .await?;

    Ok(rows)
}
