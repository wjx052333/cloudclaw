use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// 租户 ID（newtype 防止混用 UUID）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TenantId(pub Uuid);

impl TenantId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl std::fmt::Display for TenantId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl Default for TenantId {
    fn default() -> Self {
        Self::new()
    }
}

/// 会话 ID
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SessionId(pub String);

impl SessionId {
    /// 格式：{channel}_{tenant_id}_{thread_ts_or_sender}
    pub fn new(channel: &str, tenant_id: &TenantId, scope: &str) -> Self {
        Self(format!("{channel}_{tenant_id}_{scope}"))
    }
}

/// 入站消息（来自 Channel 或 API）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InboundMessage {
    pub id:         String,
    pub tenant_id:  TenantId,
    pub session_id: SessionId,
    pub sender:     String,
    pub content:    String,
    pub channel:    String,
    pub timestamp:  i64,   // Unix ms
}

/// JWT Claims（ES256）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JwtClaims {
    pub tenant_id: Uuid,
    pub user_id:   Uuid,
    pub scopes:    Vec<String>,
    pub exp:       i64,
    pub iat:       i64,
}

/// API 错误响应格式
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiError {
    pub code:    String,
    pub message: String,
}

/// 工具执行上下文（每次工具调用传入 WASM 沙箱）
#[derive(Debug, Clone)]
pub struct ToolContext {
    pub tenant_id:      TenantId,
    /// 允许工具发起 HTTP 请求的域名白名单（空列表 = 禁止全部）
    pub http_allowlist: Vec<String>,
}

/// 工具执行结果
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolResult {
    pub output:  serde_json::Value,  // 工具输出（任意 JSON）
    pub success: bool,
    pub error:   Option<String>,
}

impl ToolResult {
    pub fn ok(output: serde_json::Value) -> Self {
        Self { output, success: true, error: None }
    }
    pub fn err(msg: impl Into<String>) -> Self {
        Self { output: serde_json::Value::Null, success: false, error: Some(msg.into()) }
    }
}
