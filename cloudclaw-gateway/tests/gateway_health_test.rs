//! 集成测试：/health 和 /ready 端点完整流程
//! 运行：cargo test -p cloudclaw-gateway --test gateway_health_test

use axum::{body::Body, http::Request};
use cloudclaw_gateway::build_router;
use tower::ServiceExt;

#[tokio::test]
async fn integration_health_check() {
    // None = 跳过 JWT 中间件（/health 是公开端点）
    let app = build_router(None);
    let resp = app
        .oneshot(Request::builder().uri("/health").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);

    let body = axum::body::to_bytes(resp.into_body(), 1024).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["status"], "ok");
}

#[tokio::test]
async fn integration_ready_check() {
    let app = build_router(None);
    let resp = app
        .oneshot(Request::builder().uri("/ready").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);

    let body = axum::body::to_bytes(resp.into_body(), 1024).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["status"], "ready");
}

#[tokio::test]
async fn integration_404_for_unknown_route() {
    let app = build_router(None);
    let resp = app
        .oneshot(Request::builder().uri("/nonexistent").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), 404);
}
