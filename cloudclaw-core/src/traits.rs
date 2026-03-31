use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use crate::types::{ToolContext, ToolResult};

// ── Chat 类型 ──────────────────────────────────────────────────────────────

/// LLM 对话角色
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatRole {
    User,
    Assistant,
}

/// 对话消息（内容使用 serde_json::Value 支持 Anthropic 多种格式）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role:    ChatRole,
    pub content: serde_json::Value,
}

impl ChatMessage {
    pub fn user(text: impl Into<String>) -> Self {
        Self { role: ChatRole::User, content: serde_json::Value::String(text.into()) }
    }

    pub fn assistant_text(text: impl Into<String>) -> Self {
        Self { role: ChatRole::Assistant, content: serde_json::Value::String(text.into()) }
    }

    pub fn assistant_with_tools(text: &str, tool_calls: &[ToolCall]) -> Self {
        let mut parts: Vec<serde_json::Value> = Vec::new();
        if !text.is_empty() {
            parts.push(serde_json::json!({"type": "text", "text": text}));
        }
        for tc in tool_calls {
            parts.push(serde_json::json!({
                "type": "tool_use",
                "id":   tc.id,
                "name": tc.name,
                "input": tc.args
            }));
        }
        Self { role: ChatRole::Assistant, content: serde_json::Value::Array(parts) }
    }

    pub fn tool_results(results: &[(String, String)]) -> Self {
        let parts: Vec<serde_json::Value> = results.iter().map(|(id, content)| {
            serde_json::json!({
                "type":        "tool_result",
                "tool_use_id": id,
                "content":     content
            })
        }).collect();
        Self { role: ChatRole::User, content: serde_json::Value::Array(parts) }
    }
}

/// 工具调用
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCall {
    pub id:   String,
    pub name: String,
    pub args: serde_json::Value,
}

/// 工具规范
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name:        String,
    pub description: String,
    pub parameters:  serde_json::Value,
}

/// LLM 调用请求
#[derive(Debug, Clone)]
pub struct ChatRequest<'a> {
    pub model:      &'a str,
    pub messages:   &'a [ChatMessage],
    pub tools:      &'a [ToolSpec],
    pub max_tokens: u32,
    pub system:     Option<&'a str>,
}

impl<'a> ChatRequest<'a> {
    pub fn new(model: &'a str, messages: &'a [ChatMessage]) -> Self {
        Self { model, messages, tools: &[], max_tokens: 4096, system: None }
    }

    pub fn with_tools(mut self, tools: &'a [ToolSpec]) -> Self {
        self.tools = tools;
        self
    }

    pub fn with_system(mut self, system: &'a str) -> Self {
        self.system = Some(system);
        self
    }
}

/// LLM 停止原因
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopReason {
    EndTurn,
    ToolUse,
    MaxTokens,
}

/// LLM 调用响应
#[derive(Debug, Clone)]
pub struct ChatResponse {
    pub text:        String,
    pub tool_calls:  Vec<ToolCall>,
    pub stop_reason: StopReason,
}

impl ChatResponse {
    pub fn text(content: impl Into<String>) -> Self {
        Self { text: content.into(), tool_calls: vec![], stop_reason: StopReason::EndTurn }
    }

    pub fn with_tool_calls(text: impl Into<String>, calls: Vec<ToolCall>) -> Self {
        Self { text: text.into(), tool_calls: calls, stop_reason: StopReason::ToolUse }
    }
}

// ── Traits ─────────────────────────────────────────────────────────────────

/// LLM 提供商 trait
#[async_trait]
pub trait Provider: Send + Sync {
    async fn chat(&self, req: ChatRequest<'_>) -> anyhow::Result<ChatResponse>;
    fn name(&self) -> &str;
    fn supports_tools(&self) -> bool { true }
}

/// 工具 trait
#[async_trait]
pub trait Tool: Send + Sync {
    fn spec(&self) -> ToolSpec;
    async fn execute(&self, args: serde_json::Value, ctx: &ToolContext) -> anyhow::Result<ToolResult>;
    fn is_wasm(&self) -> bool { false }
}
