use anyhow::{anyhow, Context};
use async_trait::async_trait;
use cloudclaw_core::{ChatRequest, ChatResponse, Provider, StopReason, ToolCall};
use serde::{Deserialize, Serialize};

pub struct AnthropicProvider {
    api_key:  String,
    base_url: String,
    client:   reqwest::Client,
}

impl AnthropicProvider {
    pub fn new(api_key: impl Into<String>) -> Self {
        Self {
            api_key:  api_key.into(),
            base_url: "https://api.anthropic.com".to_string(),
            client:   reqwest::Client::new(),
        }
    }

    pub fn with_base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = url.into();
        self
    }
}

#[async_trait]
impl Provider for AnthropicProvider {
    async fn chat(&self, req: ChatRequest<'_>) -> anyhow::Result<ChatResponse> {
        let tools: Vec<AnthropicToolDef<'_>> = req.tools.iter().map(|t| AnthropicToolDef {
            name:         &t.name,
            description:  &t.description,
            input_schema: &t.parameters,
        }).collect();

        let body = AnthropicRequest {
            model:      req.model,
            max_tokens: req.max_tokens,
            messages:   req.messages,
            system:     req.system,
            tools,
        };

        // 3 retries with exponential backoff + jitter (spec §6.3)
        let mut last_err = anyhow!("no attempts made");
        for attempt in 0..3u32 {
            if attempt > 0 {
                let base_ms = 500u64 * 2u64.pow(attempt - 1);
                // Simple jitter using system time subsecond millis (avoids rand dep)
                let jitter_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .subsec_millis() as u64 % base_ms.max(1);
                let delay = std::time::Duration::from_millis(base_ms + jitter_ms);
                tokio::time::sleep(delay).await;
            }

            let result = self.client
                .post(format!("{}/v1/messages", self.base_url))
                .header("x-api-key", &self.api_key)
                .header("anthropic-version", "2023-06-01")
                .json(&body)  // sets Content-Type: application/json automatically
                .send()
                .await;

            match result {
                Err(e) => { last_err = anyhow!(e); continue; }
                Ok(resp) => {
                    if !resp.status().is_success() {
                        let status = resp.status();
                        let text = resp.text().await.unwrap_or_default();
                        last_err = anyhow!("Anthropic API error {status}: {text}");
                        // 4xx: client error, don't retry — except 429 (rate limit) which should retry
                        if status.is_client_error() && status != reqwest::StatusCode::TOO_MANY_REQUESTS { break; }
                        continue;
                    }
                    let api_resp: AnthropicResponse = resp.json().await
                        .context("failed to parse Anthropic response")?;
                    return Ok(build_chat_response(api_resp));
                }
            }
        }
        Err(last_err)
    }

    fn name(&self) -> &str { "anthropic" }
}

fn build_chat_response(api_resp: AnthropicResponse) -> ChatResponse {
    let mut text_parts = Vec::new();
    let mut tool_calls = Vec::new();

    for block in api_resp.content {
        match block {
            AnthropicContentBlock::Text { text } => text_parts.push(text),
            AnthropicContentBlock::ToolUse { id, name, input } => {
                tool_calls.push(ToolCall { id, name, args: input });
            }
        }
    }

    let stop_reason = match api_resp.stop_reason.as_str() {
        "tool_use"   => StopReason::ToolUse,
        "max_tokens" => StopReason::MaxTokens,
        _            => StopReason::EndTurn,
    };

    ChatResponse {
        text:        text_parts.join("\n"),
        tool_calls,
        stop_reason,
    }
}

// ── Internal Anthropic API serde types ──────────────────────────────────────

#[derive(Serialize)]
struct AnthropicRequest<'a> {
    model:      &'a str,
    max_tokens: u32,
    messages:   &'a [cloudclaw_core::ChatMessage],
    #[serde(skip_serializing_if = "Option::is_none")]
    system:     Option<&'a str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tools:      Vec<AnthropicToolDef<'a>>,
}

#[derive(Serialize)]
struct AnthropicToolDef<'a> {
    name:         &'a str,
    description:  &'a str,
    input_schema: &'a serde_json::Value,
}

#[derive(Deserialize)]
struct AnthropicResponse {
    content:     Vec<AnthropicContentBlock>,
    stop_reason: String,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum AnthropicContentBlock {
    Text { text: String },
    ToolUse { id: String, name: String, input: serde_json::Value },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_anthropic_provider_name() {
        let p = AnthropicProvider::new("fake-key");
        assert_eq!(p.name(), "anthropic");
    }

    #[test]
    fn test_anthropic_provider_supports_tools() {
        let p = AnthropicProvider::new("fake-key");
        assert!(p.supports_tools());
    }

    #[test]
    fn test_anthropic_provider_constructs_with_fake_key() {
        let p = AnthropicProvider::new("sk-ant-fake").with_base_url("https://api.anthropic.com");
        assert_eq!(p.name(), "anthropic");
    }

    #[test]
    fn test_anthropic_request_serializes_no_tools() {
        let messages = vec![cloudclaw_core::ChatMessage::user("hello")];
        let req = AnthropicRequest {
            model:      "claude-haiku-4-5-20251001",
            max_tokens: 512,
            messages:   &messages,
            system:     None,
            tools:      vec![],
        };
        let json = serde_json::to_string(&req).unwrap();
        assert!(json.contains("\"model\""));
        assert!(json.contains("\"messages\""));
        assert!(!json.contains("\"tools\""));
        assert!(!json.contains("\"system\""));
    }

    #[test]
    fn test_anthropic_response_deserializes_text() {
        let json = r#"{
            "content": [{"type": "text", "text": "hello world"}],
            "stop_reason": "end_turn",
            "id": "msg_01",
            "type": "message",
            "role": "assistant",
            "model": "claude-haiku-4-5-20251001",
            "usage": {"input_tokens": 10, "output_tokens": 3}
        }"#;
        let resp: AnthropicResponse = serde_json::from_str(json).unwrap();
        assert_eq!(resp.stop_reason, "end_turn");
        match &resp.content[0] {
            AnthropicContentBlock::Text { text } => assert_eq!(text, "hello world"),
            _ => panic!("expected Text block"),
        }
    }

    #[test]
    fn test_anthropic_response_deserializes_tool_use() {
        let json = r#"{
            "content": [
                {"type": "text", "text": "I'll search for you"},
                {"type": "tool_use", "id": "toolu_01", "name": "web_fetch", "input": {"url": "https://example.com"}}
            ],
            "stop_reason": "tool_use",
            "id": "msg_02",
            "type": "message",
            "role": "assistant",
            "model": "claude-haiku-4-5-20251001",
            "usage": {"input_tokens": 20, "output_tokens": 15}
        }"#;
        let resp: AnthropicResponse = serde_json::from_str(json).unwrap();
        assert_eq!(resp.stop_reason, "tool_use");
        assert_eq!(resp.content.len(), 2);
    }

    #[tokio::test]
    #[ignore = "requires ANTHROPIC_API_KEY environment variable"]
    async fn test_anthropic_real_api_chat() {
        let key = std::env::var("ANTHROPIC_API_KEY")
            .expect("ANTHROPIC_API_KEY not set");
        let provider = AnthropicProvider::new(key);
        let messages = vec![cloudclaw_core::ChatMessage::user("Say 'pong' and nothing else.")];
        let req = cloudclaw_core::ChatRequest::new("claude-haiku-4-5-20251001", &messages);
        let resp = provider.chat(req).await.unwrap();
        assert!(resp.text.to_lowercase().contains("pong"));
        assert_eq!(resp.stop_reason, cloudclaw_core::StopReason::EndTurn);
    }
}
