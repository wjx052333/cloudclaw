use cloudclaw_gateway::{auth::AuthState, build_router, config::GatewayConfig};
use std::net::SocketAddr;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive("cloudclaw_gateway=info".parse()?)
        )
        .init();

    let cfg = GatewayConfig::from_env()?;
    tracing::info!(bind = %cfg.server.bind, "cloudclaw-gateway starting");

    let addr: SocketAddr = cfg.server.bind.parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;

    // 读取 ES256 公钥，构建 AuthState
    let public_key_pem = std::fs::read(&cfg.auth.public_key_path)
        .map_err(|e| anyhow::anyhow!("cannot read public key {}: {e}", cfg.auth.public_key_path))?;
    let auth_state = AuthState::from_pem(&public_key_pem)?;

    // 传入 auth_state，中间件正式生效
    let app = build_router(Some(auth_state));
    tracing::info!("listening on {addr}");
    axum::serve(listener, app).await?;
    Ok(())
}
