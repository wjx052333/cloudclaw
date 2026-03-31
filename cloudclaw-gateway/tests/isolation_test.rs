//! M2 isolation layer integration tests
//! Tests Module cache + WASM sandbox end-to-end flow

use cloudclaw_core::{TenantId, ToolContext};
use cloudclaw_gateway::isolation::wasm_sandbox::WasmSandbox;
use cloudclaw_gateway::tools::module_cache::{evict_module, load_module};
use uuid::Uuid;

const ECHO_WAT: &str = r#"
    (module
      (func (export "execute") (param i32 i32) (result i64)
        i64.const 100
      )
    )
"#;

fn make_ctx(allowlist: Vec<String>) -> ToolContext {
    ToolContext {
        tenant_id: TenantId(Uuid::new_v4()),
        http_allowlist: allowlist,
    }
}

/// Module cache hit returns the same Arc<Module> (Arc::ptr_eq)
#[tokio::test]
async fn integration_module_cache_hit() {
    let wasm = wat::parse_str(ECHO_WAT).unwrap();
    evict_module("integ-cache-hit");
    let m1 = load_module("integ-cache-hit", &wasm).unwrap();
    let m2 = load_module("integ-cache-hit", &wasm).unwrap();
    assert!(std::sync::Arc::ptr_eq(&m1, &m2), "cache hit should return same Arc<Module>");
}

/// Cross-tenant path access is blocked
#[test]
fn integration_cross_tenant_path_blocked() {
    use cloudclaw_gateway::isolation::landlock::validate_tenant_path;
    let tid_a = "tenant-alpha";
    let tid_b = "tenant-beta";
    assert!(validate_tenant_path(tid_a, &format!("/tmp/tenants/{tid_a}/file.txt")));
    assert!(!validate_tenant_path(tid_b, &format!("/tmp/tenants/{tid_a}/file.txt")));
}

/// WASM infinite loop is killed by epoch timeout
#[test]
fn integration_wasm_execution_timeout() {
    const LOOP_WAT: &str = r#"
        (module
          (func (export "execute") (param i32 i32) (result i64)
            (block $b (loop $l br $l)) i64.const 0
          )
        )
    "#;
    let wasm = wat::parse_str(LOOP_WAT).unwrap();
    evict_module("integ-timeout");
    let module = load_module("integ-timeout", &wasm).unwrap();
    let ctx = make_ctx(vec![]);
    let sandbox = WasmSandbox::new(&ctx);
    let result = sandbox.execute_module_with_deadline(1, &module, "{}");
    assert!(result.is_err(), "infinite loop should be killed by epoch");
}
