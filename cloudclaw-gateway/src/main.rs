pub mod config;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().json().init();
    tracing::info!("cloudclaw-gateway starting");
    Ok(())
}
