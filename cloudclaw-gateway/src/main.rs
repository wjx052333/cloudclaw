use cloudclaw_gateway::build_router;
use std::net::SocketAddr;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().json().init();
    tracing::info!("cloudclaw-gateway starting");

    let addr: SocketAddr = "0.0.0.0:8080".parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("listening on {addr}");

    // Task 4 阶段 auth 尚未接入，用 None 跳过 JWT 中间件
    // Task 7 会替换为 build_router(Some(auth_state))
    let app = build_router(None);
    axum::serve(listener, app).await?;
    Ok(())
}
