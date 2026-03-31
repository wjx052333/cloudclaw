pub mod agent;
pub mod auth;
pub mod config;
pub mod error;
pub mod isolation;
pub mod providers;
pub mod ratelimit;
pub mod tools;
pub mod routes;

use axum::{middleware, Router};
use auth::AuthState;

/// 构建 Axum Router（不绑定端口，测试可直接使用）
/// auth_state: None 时跳过 JWT 中间件（仅测试用）
pub fn build_router(auth_state: Option<AuthState>) -> Router {
    let base = Router::new()
        .route("/health", axum::routing::get(routes::health::health))
        .route("/ready",  axum::routing::get(routes::health::ready));

    match auth_state {
        Some(state) => base.layer(
            middleware::from_fn_with_state(state, auth::jwt_auth_middleware)
        ),
        None => base,
    }
}
