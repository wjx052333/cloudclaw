use axum::{extract::{Request, State}, middleware::Next, response::Response};
use jsonwebtoken::{DecodingKey, Validation};

#[derive(Clone)]
pub struct AuthState {
    pub decoding_key: DecodingKey,
    pub validation:   Validation,
}

pub async fn jwt_auth_middleware(
    State(_state): State<AuthState>,
    request: Request,
    next: Next,
) -> Response {
    next.run(request).await
}
