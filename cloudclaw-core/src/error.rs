use thiserror::Error;

#[derive(Debug, Error)]
pub enum CloudclawError {
    #[error("unauthorized: {0}")]
    Unauthorized(String),

    #[error("rate limit exceeded")]
    RateLimitExceeded,

    #[error("tenant not found: {0}")]
    TenantNotFound(String),

    #[error("tool not found: {0}")]
    ToolNotFound(String),

    #[error("path not allowed: {path} for tenant {tenant_id}")]
    PathNotAllowed { tenant_id: String, path: String },

    #[error("wasm execution timeout")]
    WasmTimeout,

    #[error("database error: {0}")]
    Database(String),

    #[error("internal error: {0}")]
    Internal(String),
}
