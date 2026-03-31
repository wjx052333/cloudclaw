use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct GatewayConfig {
    pub server:    ServerConfig,
    pub database:  DatabaseConfig,
    pub redis:     RedisConfig,
    pub auth:      AuthConfig,
    pub ratelimit: RateLimitConfig,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ServerConfig {
    /// 监听地址，如 "0.0.0.0:8080"
    pub bind: String,
    /// 请求体大小上限（bytes），默认 65536（64KB）
    #[serde(default = "default_body_limit")]
    pub body_limit_bytes: usize,
    /// 请求超时（秒），默认 30
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DatabaseConfig {
    pub url: String,
    /// 最大连接数，默认 CPU×4
    pub max_connections: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RedisConfig {
    pub url: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AuthConfig {
    /// ES256 公钥路径（PEM 格式）
    pub public_key_path: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RateLimitConfig {
    /// 每租户每分钟最大请求数，默认 100
    #[serde(default = "default_per_tenant_rpm")]
    pub per_tenant_rpm: u64,
    /// 全局每分钟最大请求数，默认 10000
    #[serde(default = "default_global_rpm")]
    pub global_rpm: u64,
}

fn default_body_limit() -> usize { 65_536 }
fn default_timeout_secs() -> u64 { 30 }
fn default_per_tenant_rpm() -> u64 { 100 }
fn default_global_rpm() -> u64 { 10_000 }

impl GatewayConfig {
    pub fn from_env() -> anyhow::Result<Self> {
        let path = std::env::var("CLOUDCLAW_CONFIG")
            .unwrap_or_else(|_| "config.toml".to_string());
        let raw = std::fs::read_to_string(&path)
            .map_err(|e| anyhow::anyhow!("cannot read config {path}: {e}"))?;
        let cfg: Self = toml::from_str(&raw)
            .map_err(|e| anyhow::anyhow!("invalid config: {e}"))?;
        Ok(cfg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_config_defaults() {
        let toml = r#"
[server]
bind = "0.0.0.0:8080"

[database]
url = "postgres://cloudclaw:dev@localhost/cloudclaw"

[redis]
url = "redis://localhost:6379"

[auth]
public_key_path = "keys/ec_public.pem"

[ratelimit]
"#;
        let cfg: GatewayConfig = toml::from_str(toml).unwrap();
        assert_eq!(cfg.server.body_limit_bytes, 65_536);
        assert_eq!(cfg.server.timeout_secs, 30);
        assert_eq!(cfg.ratelimit.per_tenant_rpm, 100);
    }
}
