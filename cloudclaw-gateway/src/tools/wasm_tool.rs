use anyhow::anyhow;
use async_trait::async_trait;
use cloudclaw_core::{Tool, ToolContext, ToolResult, ToolSpec};
use std::sync::Arc;
use wasmtime::Module;

pub struct WasmTool {
    spec:   ToolSpec,
    module: Arc<Module>,
}

impl WasmTool {
    pub fn new(spec: ToolSpec, module: Arc<Module>) -> Self {
        Self { spec, module }
    }
}

#[async_trait]
impl Tool for WasmTool {
    fn spec(&self) -> ToolSpec {
        self.spec.clone()
    }

    async fn execute(
        &self,
        args: serde_json::Value,
        ctx: &ToolContext,
    ) -> anyhow::Result<ToolResult> {
        use crate::isolation::wasm_sandbox::WasmSandbox;

        let args_json = args.to_string();
        let sandbox   = WasmSandbox::new(ctx);
        let module    = Arc::clone(&self.module);

        // spawn_blocking: WasmSandbox::execute_with_args is synchronous CPU work.
        // Wrapping in spawn_blocking prevents blocking the Tokio runtime.
        // M5 will upgrade to wasmtime's call_async + async feature to remove this.
        let result = tokio::task::spawn_blocking(move || {
            sandbox.execute_with_args(&module, &args_json)
        })
        .await
        .map_err(|e| anyhow!("spawn_blocking panicked: {e}"))??;

        Ok(ToolResult::ok(result))
    }

    fn is_wasm(&self) -> bool { true }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cloudclaw_core::TenantId;
    use crate::tools::module_cache::{evict_module, load_module};
    use uuid::Uuid;

    /// WAT fixture: ignores args, stores JSON at offset 2048, returns packed ptr|len
    const ECHO_WAT: &str = r#"
        (module
          (memory (export "memory") 1)
          (data (i32.const 2048) "{\"status\":\"ok\",\"echo\":true}")
          (func (export "execute") (param $args_ptr i32) (param $args_len i32) (result i64)
            (i64.or
              (i64.shl (i64.const 2048) (i64.const 32))
              (i64.const 27)
            )
          )
        )
    "#;
    // "{\"status\":\"ok\",\"echo\":true}" = 27 chars

    fn make_spec(name: &str) -> ToolSpec {
        ToolSpec {
            name:        name.to_string(),
            description: "A test WASM tool".to_string(),
            parameters:  serde_json::json!({"type": "object", "properties": {}}),
        }
    }

    fn make_ctx() -> ToolContext {
        ToolContext {
            tenant_id:      TenantId(Uuid::new_v4()),
            http_allowlist: vec![],
        }
    }

    #[test]
    fn test_wasm_tool_spec_matches() {
        let wasm = wat::parse_str(ECHO_WAT).unwrap();
        evict_module("wasm-tool-spec-test");
        let module = load_module("wasm-tool-spec-test", &wasm).unwrap();
        let spec = make_spec("echo_tool");
        let tool = WasmTool::new(spec.clone(), module);
        assert_eq!(tool.spec().name, "echo_tool");
        assert!(tool.is_wasm());
    }

    #[tokio::test]
    async fn test_wasm_tool_execute_returns_result() {
        let wasm = wat::parse_str(ECHO_WAT).unwrap();
        evict_module("wasm-tool-execute-test");
        let module = load_module("wasm-tool-execute-test", &wasm).unwrap();
        let tool = WasmTool::new(make_spec("echo_tool"), module);
        let ctx = make_ctx();
        let result = tool.execute(serde_json::json!({}), &ctx).await.unwrap();
        assert!(result.success);
        assert_eq!(result.output["status"], "ok");
    }
}
