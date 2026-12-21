use thiserror::Error;

/// Errors surfaced to hosts. Messages must not contain secrets.
#[derive(Debug, Error)]
pub enum AppError {
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("not permitted: {0}")]
    Forbidden(String),
    #[error("conflict: {0}")]
    Conflict(String),
    /// Temporarily impossible (unreachable storage, missing external tool,
    /// timeout). Never remembered as a permanent failure.
    #[error("unavailable: {0}")]
    Unavailable(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    /// A quota of the tenant is used up (ADR 0066).
    #[error("quota exceeded: {0}")]
    QuotaExceeded(String),
    #[error("internal error: {0}")]
    Internal(String),
}

pub type AppResult<T> = Result<T, AppError>;

impl AppError {
    pub fn internal(err: impl std::fmt::Display) -> Self {
        Self::Internal(err.to_string())
    }
}
