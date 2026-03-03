use thiserror::Error;

#[derive(Debug, Error)]
pub enum NotableError {
    #[error("Notebook not found: {0}")]
    NotebookNotFound(String),

    #[error("Note not found: {0}")]
    NoteNotFound(String),

    #[error("Tag not found: {0}")]
    TagNotFound(String),

    #[error("A notebook named '{0}' already exists")]
    NotebookAlreadyExists(String),

    #[error("A tag named '{0}' already exists")]
    TagAlreadyExists(String),

    #[error("Database error: {0}")]
    Database(#[from] sqlx::Error),
}
