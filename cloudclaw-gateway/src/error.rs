use axum::{http::StatusCode, response::IntoResponse, Json};
use cloudclaw_core::{ApiError, CloudclawError};

/// Newtype wrapper that lets us impl `IntoResponse` for `CloudclawError`
/// without violating the orphan rule (neither `IntoResponse` nor
/// `CloudclawError` is defined in this crate, so we need a local type).
pub struct GatewayError(pub CloudclawError);

impl From<CloudclawError> for GatewayError {
    fn from(e: CloudclawError) -> Self {
        GatewayError(e)
    }
}

impl IntoResponse for GatewayError {
    fn into_response(self) -> axum::response::Response {
        let e = self.0;
        let (status, code) = match &e {
            CloudclawError::Unauthorized(_)     => (StatusCode::UNAUTHORIZED,           "unauthorized"),
            CloudclawError::RateLimitExceeded   => (StatusCode::TOO_MANY_REQUESTS,      "rate_limit_exceeded"),
            CloudclawError::TenantNotFound(_)   => (StatusCode::NOT_FOUND,              "tenant_not_found"),
            CloudclawError::ToolNotFound(_)     => (StatusCode::NOT_FOUND,              "tool_not_found"),
            CloudclawError::PathNotAllowed {..} => (StatusCode::FORBIDDEN,              "path_not_allowed"),
            CloudclawError::WasmTimeout         => (StatusCode::GATEWAY_TIMEOUT,        "wasm_timeout"),
            CloudclawError::Database(_)         => (StatusCode::INTERNAL_SERVER_ERROR,  "database_error"),
            CloudclawError::Internal(_)         => (StatusCode::INTERNAL_SERVER_ERROR,  "internal_error"),
        };
        (status, Json(ApiError {
            code:    code.to_string(),
            message: e.to_string(),
        })).into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::StatusCode;

    fn status(e: CloudclawError) -> StatusCode {
        use axum::response::IntoResponse;
        GatewayError(e).into_response().status()
    }

    #[test]
    fn test_unauthorized_is_401() {
        assert_eq!(status(CloudclawError::Unauthorized("bad token".into())), StatusCode::UNAUTHORIZED);
    }

    #[test]
    fn test_rate_limit_is_429() {
        assert_eq!(status(CloudclawError::RateLimitExceeded), StatusCode::TOO_MANY_REQUESTS);
    }

    #[test]
    fn test_tenant_not_found_is_404() {
        assert_eq!(status(CloudclawError::TenantNotFound("t1".into())), StatusCode::NOT_FOUND);
    }

    #[test]
    fn test_tool_not_found_is_404() {
        assert_eq!(status(CloudclawError::ToolNotFound("tool".into())), StatusCode::NOT_FOUND);
    }

    #[test]
    fn test_path_not_allowed_is_403() {
        assert_eq!(
            status(CloudclawError::PathNotAllowed {
                tenant_id: "t1".into(),
                path: "/secret".into(),
            }),
            StatusCode::FORBIDDEN,
        );
    }

    #[test]
    fn test_wasm_timeout_is_504() {
        assert_eq!(status(CloudclawError::WasmTimeout), StatusCode::GATEWAY_TIMEOUT);
    }

    #[test]
    fn test_database_error_is_500() {
        assert_eq!(status(CloudclawError::Database("conn failed".into())), StatusCode::INTERNAL_SERVER_ERROR);
    }

    #[test]
    fn test_internal_error_is_500() {
        assert_eq!(status(CloudclawError::Internal("oops".into())), StatusCode::INTERNAL_SERVER_ERROR);
    }
}
