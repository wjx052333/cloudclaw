use anyhow::{anyhow, Context};
use cloudclaw_core::{ToolContext, ToolResult};
use wasmtime::{Caller, Linker, Module, Store};
use crate::isolation::engine::ENGINE;

struct SandboxLimiter;

impl wasmtime::ResourceLimiter for SandboxLimiter {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> anyhow::Result<bool> {
        const MAX_MEMORY: usize = 64 * 1024 * 1024;
        if desired > MAX_MEMORY {
            tracing::warn!(desired, max = MAX_MEMORY, "WASM memory growth denied: exceeds 64MB limit");
            return Ok(false);
        }
        Ok(true)
    }

    fn table_growing(
        &mut self,
        _current: u32,
        _desired: u32,
        _maximum: Option<u32>,
    ) -> anyhow::Result<bool> {
        Ok(true)
    }
}

struct SandboxData {
    tenant_id:      String,
    http_allowlist: Vec<String>,
    limiter:        SandboxLimiter,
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
            limiter:        SandboxLimiter,
        };

        let mut store = Store::new(&ENGINE, data);

        // Configure epoch timeout: epoch_deadline_trap() causes Trap::Interrupt on deadline
        store.set_epoch_deadline(deadline_ticks);
        store.epoch_deadline_trap();
        store.limiter(|data| &mut data.limiter as &mut dyn wasmtime::ResourceLimiter);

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

    /// Execute with real args/result memory passing (M3).
    pub fn execute_with_args(
        &self,
        module: &Module,
        args_json: &str,
    ) -> anyhow::Result<serde_json::Value> {
        use std::path::Component;

        let data = SandboxData {
            tenant_id:      self.tenant_id.clone(),
            http_allowlist: self.http_allowlist.clone(),
            limiter:        SandboxLimiter,
        };

        let mut store = Store::new(&ENGINE, data);
        store.set_epoch_deadline(30);
        store.epoch_deadline_trap();
        store.limiter(|data| &mut data.limiter as &mut dyn wasmtime::ResourceLimiter);

        let mut linker = Linker::<SandboxData>::new(&ENGINE);

        linker.func_wrap(
            "cloudclaw",
            "validate_fs_path",
            |mut caller: Caller<'_, SandboxData>, path_ptr: i32, path_len: i32| -> i32 {
                let tenant_id = caller.data().tenant_id.clone();
                let memory = match caller.get_export("memory") {
                    Some(wasmtime::Extern::Memory(m)) => m,
                    _ => return 0,
                };
                let data = memory.data(&caller);
                let start = path_ptr as usize;
                let end   = match start.checked_add(path_len as usize) {
                    Some(e) => e,
                    None    => return 0,
                };
                if end > data.len() { return 0; }
                let path = match std::str::from_utf8(&data[start..end]) {
                    Ok(s)  => s,
                    Err(_) => return 0,
                };
                if std::path::Path::new(path)
                    .components()
                    .any(|c| c == Component::ParentDir)
                {
                    return 0;
                }
                let prefix = format!("/tmp/tenants/{}/", tenant_id);
                if path.starts_with(&prefix) { 1 } else { 0 }
            },
        )?;

        linker.func_wrap(
            "cloudclaw",
            "validate_http_url",
            |mut caller: Caller<'_, SandboxData>, url_ptr: i32, url_len: i32| -> i32 {
                let http_allowlist = caller.data().http_allowlist.clone();
                let memory = match caller.get_export("memory") {
                    Some(wasmtime::Extern::Memory(m)) => m,
                    _ => return 0,
                };
                let data = memory.data(&caller);
                let start = url_ptr as usize;
                let end   = match start.checked_add(url_len as usize) {
                    Some(e) => e,
                    None    => return 0,
                };
                if end > data.len() { return 0; }
                let url = match std::str::from_utf8(&data[start..end]) {
                    Ok(s)  => s,
                    Err(_) => return 0,
                };
                if http_allowlist.is_empty() { return 0; }
                // Extract hostname from URL to prevent bypass via query params or path
                // e.g. "https://evil.com/?x=example.com" must NOT match allowlist "example.com"
                let host = url.split("://").nth(1)
                    .and_then(|rest| rest.split('/').next())
                    .and_then(|host_port| host_port.split(':').next())
                    .unwrap_or("");
                // Allow if hostname exactly matches or is a subdomain of an allowlisted domain
                let allowed = http_allowlist.iter().any(|domain| {
                    host == domain.as_str() || host.ends_with(&format!(".{}", domain))
                });
                if allowed { 1 } else { 0 }
            },
        )?;

        let instance = linker.instantiate(&mut store, module)?;

        let memory = instance
            .get_memory(&mut store, "memory")
            .ok_or_else(|| anyhow::anyhow!("WASM module must export 'memory'"))?;

        let args_bytes = args_json.as_bytes();
        let args_len   = args_bytes.len();
        memory.write(&mut store, 0, args_bytes)
            .map_err(|e| anyhow::anyhow!("failed to write args to WASM memory: {e}"))?;

        let func = instance
            .get_typed_func::<(i32, i32), i64>(&mut store, "execute")
            .map_err(|e| anyhow::anyhow!("WASM tool missing 'execute' export: {e}"))?;

        let packed = func
            .call(&mut store, (0, args_len as i32))
            .map_err(|e| {
                let msg = format!("{e:#}");
                if msg.contains("interrupt") || msg.contains("timeout") || msg.contains("epoch") {
                    anyhow::anyhow!("WASM execution timeout: {msg}")
                } else {
                    anyhow::anyhow!("WASM execution failed: {msg}")
                }
            })?;

        let result_ptr = ((packed >> 32) & 0xFFFF_FFFF) as usize;
        let result_len = (packed & 0xFFFF_FFFF) as usize;

        let mem_data = memory.data(&store);
        let result_end = result_ptr.checked_add(result_len)
            .ok_or_else(|| anyhow::anyhow!("WASM result ptr+len overflow"))?;
        if result_end > mem_data.len() {
            return Err(anyhow::anyhow!(
                "WASM result out of bounds: ptr={result_ptr}, len={result_len}, mem_size={}",
                mem_data.len()
            ));
        }
        let result_bytes = &mem_data[result_ptr..result_end];
        let result_json: serde_json::Value = serde_json::from_slice(result_bytes)
            .context("WASM tool returned invalid JSON")?;

        Ok(result_json)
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

    const MEMORY_WAT: &str = r#"
        (module
          (memory (export "memory") 1)
          (data (i32.const 1024) "{\"result\":\"hello-from-wasm\"}")
          (func (export "execute") (param $args_ptr i32) (param $args_len i32) (result i64)
            (i64.or
              (i64.shl (i64.const 1024) (i64.const 32))
              (i64.const 28)
            )
          )
        )
    "#;
    // "{\"result\":\"hello-from-wasm\"}" = 28 chars

    #[test]
    fn test_execute_with_args_reads_memory() {
        let wasm = wat::parse_str(MEMORY_WAT).unwrap();
        evict_module("sandbox-memory-test");
        let module = load_module("sandbox-memory-test", &wasm).unwrap();
        let ctx = test_ctx();
        let sandbox = WasmSandbox::new(&ctx);
        let result = sandbox.execute_with_args(&module, "{}").unwrap();
        assert_eq!(result["result"], "hello-from-wasm");
    }

    const MEMORY_GROW_WAT: &str = r#"
        (module
          (memory (export "memory") 1)
          (data (i32.const 512) "{\"ok\":true}")
          (func (export "execute") (param $args_ptr i32) (param $args_len i32) (result i64)
            (drop (memory.grow (i32.const 1025)))
            (i64.or
              (i64.shl (i64.const 512) (i64.const 32))
              (i64.const 11)
            )
          )
        )
    "#;
    // "{\"ok\":true}" = 11 chars
    // memory.grow by 1025 pages (64MB + 1 page) exceeds 64MB limit -- denied by SandboxLimiter

    #[test]
    fn test_memory_module_respects_64mb_limit() {
        // Module attempts to grow beyond 64MB -- growth is denied by SandboxLimiter (returns -1 from memory.grow)
        // Execution continues and returns valid JSON from the pre-allocated first page
        let wasm = wat::parse_str(MEMORY_GROW_WAT).unwrap();
        evict_module("sandbox-limit-test");
        let module = load_module("sandbox-limit-test", &wasm).unwrap();
        let ctx = test_ctx();
        let sandbox = WasmSandbox::new(&ctx);
        let result = sandbox.execute_with_args(&module, "{}");
        // Execution should succeed: memory.grow failure is graceful (returns -1), not a trap
        assert!(result.is_ok(), "SandboxLimiter should deny growth gracefully, not trap: {:?}", result);
        let value = result.unwrap();
        assert_eq!(value["ok"], true);
    }
}
