use anyhow::anyhow;
use cloudclaw_core::{
    ChatMessage, ChatRequest, ChatResponse, InboundMessage,
    Provider, StopReason, Tool, ToolContext,
};

/// Agent main loop (single-tenant, no Memory, M3 version)
pub struct AgentLoop {
    pub max_iterations: usize,
    pub model: String,
}

impl AgentLoop {
    pub fn new(model: impl Into<String>) -> Self {
        Self { max_iterations: 10, model: model.into() }
    }

    /// Run one conversation turn.
    /// Returns: final assistant text response.
    pub async fn run(
        &self,
        message:  &InboundMessage,
        provider: &dyn Provider,
        tools:    &[&dyn Tool],
        ctx:      &ToolContext,
    ) -> anyhow::Result<String> {
        let tool_specs: Vec<_> = tools.iter().map(|t| t.spec()).collect();
        let mut messages = vec![ChatMessage::user(&message.content)];

        for iteration in 0..self.max_iterations {
            tracing::debug!(
                iteration,
                tenant_id = %message.tenant_id,
                "AgentLoop iteration"
            );

            let req = ChatRequest::new(&self.model, &messages)
                .with_tools(&tool_specs);
            let resp = provider.chat(req).await?;

            if resp.stop_reason != StopReason::ToolUse || resp.tool_calls.is_empty() {
                return Ok(resp.text);
            }

            messages.push(ChatMessage::assistant_with_tools(&resp.text, &resp.tool_calls));

            let mut tool_results: Vec<(String, String)> = Vec::new();
            for tool_call in &resp.tool_calls {
                let tool = tools.iter()
                    .find(|t| t.spec().name == tool_call.name)
                    .ok_or_else(|| anyhow!(
                        "tool '{}' requested by LLM but not registered", tool_call.name
                    ))?;

                let result = tool.execute(tool_call.args.clone(), ctx).await?;
                let content = if result.success {
                    result.output.to_string()
                } else {
                    format!("error: {}", result.error.unwrap_or_default())
                };
                tool_results.push((tool_call.id.clone(), content));
                tracing::debug!(
                    tool = tool_call.name,
                    iteration,
                    "tool executed successfully"
                );
            }

            messages.push(ChatMessage::tool_results(&tool_results));
        }

        Err(anyhow!(
            "AgentLoop: max iterations ({}) exceeded without reaching end_turn",
            self.max_iterations
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cloudclaw_core::{TenantId, ToolResult, ToolSpec};
    use std::sync::Mutex;
    use std::collections::VecDeque;
    use uuid::Uuid;

    // ── MockProvider ──────────────────────────────────────────────────────────

    struct MockProvider {
        responses: Mutex<VecDeque<ChatResponse>>,
    }

    impl MockProvider {
        fn new(responses: Vec<ChatResponse>) -> Self {
            Self { responses: Mutex::new(VecDeque::from(responses)) }
        }
    }

    #[async_trait::async_trait]
    impl Provider for MockProvider {
        async fn chat(&self, _req: ChatRequest<'_>) -> anyhow::Result<ChatResponse> {
            self.responses
                .lock()
                .unwrap()
                .pop_front()
                .ok_or_else(|| anyhow!("MockProvider: no more responses configured"))
        }
        fn name(&self) -> &str { "mock" }
    }

    // ── MockTool ──────────────────────────────────────────────────────────────

    struct MockTool {
        name:   String,
        result: serde_json::Value,
    }

    impl MockTool {
        fn new(name: &str, result: serde_json::Value) -> Self {
            Self { name: name.to_string(), result }
        }
    }

    #[async_trait::async_trait]
    impl Tool for MockTool {
        fn spec(&self) -> ToolSpec {
            ToolSpec {
                name:        self.name.clone(),
                description: "A mock tool for testing".to_string(),
                parameters:  serde_json::json!({"type": "object", "properties": {}}),
            }
        }

        async fn execute(
            &self,
            _args: serde_json::Value,
            _ctx: &ToolContext,
        ) -> anyhow::Result<ToolResult> {
            Ok(ToolResult::ok(self.result.clone()))
        }
    }

    // ── Helpers ───────────────────────────────────────────────────────────────

    fn make_message(content: &str) -> InboundMessage {
        let tid = TenantId(Uuid::new_v4());
        InboundMessage {
            id:         Uuid::new_v4().to_string(),
            tenant_id:  tid,
            session_id: cloudclaw_core::SessionId::new("test", &tid, "scope"),
            sender:     "user".to_string(),
            content:    content.to_string(),
            channel:    "test".to_string(),
            timestamp:  0,
        }
    }

    fn make_ctx() -> ToolContext {
        ToolContext {
            tenant_id:      TenantId(Uuid::new_v4()),
            http_allowlist: vec![],
        }
    }

    // ── Tests ─────────────────────────────────────────────────────────────────

    /// TC-AGENT-001: Single turn, no tool calls
    #[tokio::test]
    async fn test_single_turn_no_tool_calls() {
        let provider = MockProvider::new(vec![
            ChatResponse::text("Hello! How can I help you today?"),
        ]);
        let agent_loop = AgentLoop::new("claude-haiku-4-5-20251001");
        let msg = make_message("Hello");
        let ctx = make_ctx();
        let result = agent_loop.run(&msg, &provider, &[], &ctx).await.unwrap();
        assert_eq!(result, "Hello! How can I help you today?");
    }

    /// TC-AGENT-002: Tool call then final text response
    #[tokio::test]
    async fn test_tool_call_then_final_response() {
        let tool_call = cloudclaw_core::ToolCall {
            id:   "toolu_01".to_string(),
            name: "mock_search".to_string(),
            args: serde_json::json!({"query": "Rust programming"}),
        };
        let provider = MockProvider::new(vec![
            ChatResponse::with_tool_calls("I'll search for that.", vec![tool_call]),
            ChatResponse::text("Rust is a systems programming language."),
        ]);
        let mock_tool = MockTool::new("mock_search", serde_json::json!({"results": ["Rust is great"]}));
        let agent_loop = AgentLoop::new("claude-haiku-4-5-20251001");
        let msg = make_message("Tell me about Rust");
        let ctx = make_ctx();
        let result = agent_loop.run(
            &msg, &provider, &[&mock_tool as &dyn Tool], &ctx
        ).await.unwrap();
        assert_eq!(result, "Rust is a systems programming language.");
    }

    /// TC-AGENT-003: Exceeds max iterations returns error
    #[tokio::test]
    async fn test_max_iterations_exceeded_returns_error() {
        let tool_call = cloudclaw_core::ToolCall {
            id:   "toolu_loop".to_string(),
            name: "endless_tool".to_string(),
            args: serde_json::json!({}),
        };
        let mut responses: Vec<ChatResponse> = Vec::new();
        for _ in 0..15 {
            responses.push(ChatResponse::with_tool_calls("", vec![tool_call.clone()]));
        }
        let provider = MockProvider::new(responses);
        let mock_tool = MockTool::new("endless_tool", serde_json::json!({"done": false}));
        let agent_loop = AgentLoop::new("claude-haiku-4-5-20251001");
        let msg = make_message("Loop forever");
        let ctx = make_ctx();
        let result = agent_loop.run(
            &msg, &provider, &[&mock_tool as &dyn Tool], &ctx
        ).await;
        assert!(result.is_err());
        let err = result.unwrap_err().to_string();
        assert!(
            err.contains("max") || err.contains("iteration"),
            "error should mention max iterations, got: {err}"
        );
    }

    /// TC-AGENT-004: Unknown tool requested by LLM returns error
    #[tokio::test]
    async fn test_unknown_tool_returns_error() {
        let tool_call = cloudclaw_core::ToolCall {
            id:   "toolu_unknown".to_string(),
            name: "nonexistent_tool".to_string(),
            args: serde_json::json!({}),
        };
        let provider = MockProvider::new(vec![
            ChatResponse::with_tool_calls("", vec![tool_call]),
        ]);
        let agent_loop = AgentLoop::new("claude-haiku-4-5-20251001");
        let msg = make_message("Use a tool that doesn't exist");
        let ctx = make_ctx();
        let result = agent_loop.run(&msg, &provider, &[], &ctx).await;
        assert!(result.is_err());
    }
}
