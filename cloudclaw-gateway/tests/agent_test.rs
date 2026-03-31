//! M3 Agent Core integration tests
//! Verifies AgentLoop + MockProvider + WasmTool end-to-end flow

use cloudclaw_core::{ChatResponse, InboundMessage, SessionId, TenantId, ToolCall, ToolContext};
use cloudclaw_gateway::agent::loop_::AgentLoop;
use cloudclaw_gateway::tools::module_cache::{evict_module, load_module};
use cloudclaw_gateway::tools::wasm_tool::WasmTool;
use cloudclaw_core::{ChatRequest, Provider, ToolSpec};
use std::sync::Mutex;
use std::collections::VecDeque;
use uuid::Uuid;

// ── MockProvider ──────────────────────────────────────────────────────────────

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
            .ok_or_else(|| anyhow::anyhow!("no more responses"))
    }
    fn name(&self) -> &str { "mock" }
}

// ── WAT tool fixture ──────────────────────────────────────────────────────────

/// WAT: execute(args_ptr, args_len) → packed ptr|len pointing to fixed JSON
const TOOL_WAT: &str = r#"
    (module
      (memory (export "memory") 1)
      (data (i32.const 2048) "{\"result\":\"wasm-tool-ok\"}")
      (func (export "execute") (param $args_ptr i32) (param $args_len i32) (result i64)
        (i64.or
          (i64.shl (i64.const 2048) (i64.const 32))
          (i64.const 25)
        )
      )
    )
"#;
// {"result":"wasm-tool-ok"} = 25 chars

fn make_wasm_tool(name: &str) -> WasmTool {
    let wasm = wat::parse_str(TOOL_WAT).unwrap();
    evict_module(name);
    let module = load_module(name, &wasm).unwrap();
    let spec = ToolSpec {
        name:        name.to_string(),
        description: "Integration test WASM tool".to_string(),
        parameters:  serde_json::json!({"type": "object", "properties": {}}),
    };
    WasmTool::new(spec, module)
}

fn make_msg(content: &str) -> InboundMessage {
    let tid = TenantId(Uuid::new_v4());
    InboundMessage {
        id:         Uuid::new_v4().to_string(),
        tenant_id:  tid,
        session_id: SessionId::new("test", &tid, "integ"),
        sender:     "integration-test".to_string(),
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

/// TC-AGENT-INTEG-001: Single turn, no tools, MockProvider returns text
#[tokio::test]
async fn integration_agent_single_turn() {
    let provider = MockProvider::new(vec![
        ChatResponse::text("Integration response: all good"),
    ]);
    let agent = AgentLoop::new("claude-haiku-4-5-20251001");
    let msg = make_msg("Hello integration");
    let ctx = make_ctx();
    let result = agent.run(&msg, &provider, &[], &ctx).await.unwrap();
    assert_eq!(result, "Integration response: all good");
}

/// TC-AGENT-INTEG-002: Tool call + WasmTool execution end-to-end
#[tokio::test]
async fn integration_agent_wasm_tool_call() {
    let tool_call = ToolCall {
        id:   "integ_toolu_01".to_string(),
        name: "integ-wasm-tool".to_string(),
        args: serde_json::json!({"input": "test"}),
    };
    let provider = MockProvider::new(vec![
        ChatResponse::with_tool_calls("Calling WASM tool.", vec![tool_call]),
        ChatResponse::text("WASM tool executed successfully."),
    ]);
    let wasm_tool = make_wasm_tool("integ-wasm-tool");
    let agent = AgentLoop::new("claude-haiku-4-5-20251001");
    let msg = make_msg("Use the WASM tool");
    let ctx = make_ctx();
    let result = agent.run(
        &msg, &provider, &[&wasm_tool as &dyn cloudclaw_core::Tool], &ctx
    ).await.unwrap();
    assert_eq!(result, "WASM tool executed successfully.");
}
