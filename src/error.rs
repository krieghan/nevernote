use thiserror::Error;

#[derive(Debug, Error)]
pub enum NevernoteError {
    #[error("Notebook not found: {0}")]
    NotebookNotFound(String),

    #[error("Note not found: {0}")]
    NoteNotFound(String),

    #[error("Tag not found: {0}")]
    TagNotFound(String),

    #[error("A notebook named '{0}' already exists")]
    NotebookAlreadyExists(String),

    #[error("User not found: {0}")]
    UserNotFound(String),

    #[error("Access denied")]
    Forbidden,

    #[error("Database error: {0}")]
    Database(#[from] sqlx::Error),
}
