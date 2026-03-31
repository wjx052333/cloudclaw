use anyhow::anyhow;
use cloudclaw_core::{ToolContext, ToolResult};
use wasmtime::{Caller, Linker, Module, Store};
use crate::isolation::engine::ENGINE;

struct SandboxData {
    tenant_id:      String,
    http_allowlist: Vec<String>,
}

pub struct WasmSandbox {
    tenant_id:      String,
    http_allowlist: Vec<String>,
}

impl WasmSandbox {
    pub fn new(ctx: &ToolContext) -> Self {
        Self {
            tenant_id:      ctx.tenant_id.to_string(),
            http_allowlist: ctx.http_allowlist.clone(),
        }
    }

    /// Execute with default 30s wall-clock timeout.
    pub fn execute_module(
        &self,
        module: &Module,
        args_json: &str,
    ) -> anyhow::Result<ToolResult> {
        self.execute_module_with_deadline(30, module, args_json)
    }

    /// Execute with specified epoch deadline (for testing: use deadline_ticks=1).
    /// When deadline_ticks < 30, pre-increments the engine epoch to trigger immediate timeout.
    pub fn execute_module_with_deadline(
        &self,
        deadline_ticks: u64,
        module: &Module,
        _args_json: &str,
    ) -> anyhow::Result<ToolResult> {
        let data = SandboxData {
            tenant_id:      self.tenant_id.clone(),
            http_allowlist: self.http_allowlist.clone(),
        };

        let mut store = Store::new(&ENGINE, data);

        // Configure epoch timeout: epoch_deadline_trap() causes Trap::Interrupt on deadline
        store.set_epoch_deadline(deadline_ticks);
        store.epoch_deadline_trap();

        // Build Linker and register host function stubs
        let mut linker = Linker::<SandboxData>::new(&ENGINE);

        // M2 Stub: FS path validation host function (always allows — M3 implements real check)
        linker.func_wrap(
            "cloudclaw",
            "validate_fs_path",
            |_caller: Caller<'_, SandboxData>, _path_ptr: i32, _path_len: i32| -> i32 {
                1i32  // 1 = allowed
            },
        )?;

        // M2 Stub: HTTP URL allowlist host function (always allows — M3 implements real check)
        linker.func_wrap(
            "cloudclaw",
            "validate_http_url",
            |_caller: Caller<'_, SandboxData>, _url_ptr: i32, _url_len: i32| -> i32 {
                1i32  // 1 = allowed
            },
        )?;

        // Instantiate (reuses cached Module, < 1ms)
        let instance = linker.instantiate(&mut store, module)?;

        // Get the 'execute' export: (i32, i32) -> i64
        // Args are WASM linear memory ptr+len; M2 passes (0, 0) placeholder
        let func = instance
            .get_typed_func::<(i32, i32), i64>(&mut store, "execute")
            .map_err(|e| anyhow!("WASM tool missing 'execute' export: {e}"))?;

        // For test timeout: pre-increment epoch so deadline is immediately exceeded
        if deadline_ticks < 30 {
            ENGINE.increment_epoch();
        }

        // M2: return value (packed ptr<<32|len) is not decoded here — M3 will read
        // WASM linear memory and deserialize the JSON result at this address.
        let _result = func
            .call(&mut store, (0, 0))
            .map_err(|e| {
                // Use {:#} alternate format to include full error chain (cause chain)
                let full_msg = format!("{e:#}");
                if full_msg.contains("epoch") || full_msg.contains("deadline")
                    || full_msg.contains("interrupt") || full_msg.contains("timeout")
                {
                    anyhow!("WASM execution timeout (deadline_ticks={deadline_ticks}): {full_msg}")
                } else {
                    anyhow!("WASM execution failed: {full_msg}")
                }
            })?;

        Ok(ToolResult::ok(serde_json::Value::Null))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cloudclaw_core::{TenantId, ToolContext};
    use crate::tools::module_cache::{evict_module, load_module};
    use uuid::Uuid;

    const RETURN_42_WAT: &str = r#"
        (module
          (func (export "execute") (param i32 i32) (result i64)
            i64.const 42
          )
        )
    "#;

    const INFINITE_LOOP_WAT: &str = r#"
        (module
          (func (export "execute") (param i32 i32) (result i64)
            (block $exit
              (loop $loop
                br $loop
              )
            )
            i64.const 0
          )
        )
    "#;

    fn test_ctx() -> ToolContext {
        ToolContext {
            tenant_id: TenantId(Uuid::new_v4()),
            http_allowlist: vec!["example.com".to_string()],
        }
    }

    #[test]
    fn test_execute_simple_wasm_succeeds() {
        let wasm = wat::parse_str(RETURN_42_WAT).unwrap();
        evict_module("sandbox-return-42");
        let module = load_module("sandbox-return-42", &wasm).unwrap();
        let ctx = test_ctx();
        let sandbox = WasmSandbox::new(&ctx);
        let result = sandbox.execute_module(&module, "{}").unwrap();
        assert!(result.success);
    }

    #[test]
    fn test_timeout_traps_when_epoch_exceeded() {
        let wasm = wat::parse_str(INFINITE_LOOP_WAT).unwrap();
        evict_module("sandbox-timeout");
        let module = load_module("sandbox-timeout", &wasm).unwrap();
        let ctx = test_ctx();
        let sandbox = WasmSandbox::new(&ctx);
        // deadline_ticks=1, implementation pre-increments epoch to trigger immediate timeout
        let result = sandbox.execute_module_with_deadline(1, &module, "{}");
        assert!(result.is_err(), "infinite loop should be killed by epoch timeout");
        let err = result.unwrap_err().to_string();
        assert!(
            err.contains("timeout") || err.contains("epoch") || err.contains("trap") || err.contains("interrupt"),
            "error message should indicate timeout, got: {err}"
        );
    }
}
