use std::sync::{Arc, LazyLock};
use dashmap::DashMap;
use wasmtime::Module;

/// Global Module cache: tool_name → Arc<Module>
/// Module compilation is expensive; caching allows instantiation < 1ms
pub static MODULE_CACHE: LazyLock<DashMap<String, Arc<Module>>> =
    LazyLock::new(DashMap::new);

pub fn load_module(name: &str, wasm_bytes: &[u8]) -> anyhow::Result<Arc<Module>> {
    use crate::isolation::engine::ENGINE;
    // DashMap::entry provides atomic check-then-insert, avoiding concurrent double-compile
    let entry = MODULE_CACHE.entry(name.to_string())
        .or_try_insert_with(|| -> anyhow::Result<Arc<Module>> {
            let module = Arc::new(Module::new(&ENGINE, wasm_bytes)?);
            tracing::info!(tool = name, "WASM module compiled and cached");
            Ok(module)
        })?;
    Ok(Arc::clone(&*entry))
}

pub fn get_cached_module(name: &str) -> Option<Arc<Module>> {
    MODULE_CACHE.get(name).map(|entry| Arc::clone(&*entry))
}

pub fn evict_module(name: &str) {
    MODULE_CACHE.remove(name);
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIMPLE_WAT: &str = r#"
        (module
          (func (export "execute") (param i32 i32) (result i64)
            i64.const 42
          )
        )
    "#;

    #[test]
    fn test_load_module_compiles_wat() {
        let wasm = wat::parse_str(SIMPLE_WAT).expect("parse WAT");
        let module = load_module("test-simple", &wasm).expect("load module");
        assert!(Arc::strong_count(&module) >= 1);
    }

    #[test]
    fn test_cache_hit_returns_same_arc() {
        let wasm = wat::parse_str(SIMPLE_WAT).expect("parse WAT");
        evict_module("test-cache-hit");
        let m1 = load_module("test-cache-hit", &wasm).expect("load 1");
        let m2 = load_module("test-cache-hit", &wasm).expect("load 2");
        assert!(Arc::ptr_eq(&m1, &m2), "cache hit should return same Arc");
    }

    #[test]
    fn test_cache_miss_returns_none() {
        let result = get_cached_module("definitely-not-in-cache-xyz-12345");
        assert!(result.is_none());
    }

    #[test]
    fn test_get_cached_module_after_load() {
        let wasm = wat::parse_str(SIMPLE_WAT).expect("parse WAT");
        evict_module("test-get-after-load");
        let loaded = load_module("test-get-after-load", &wasm).expect("load");
        let cached = get_cached_module("test-get-after-load").expect("should be cached");
        assert!(Arc::ptr_eq(&loaded, &cached));
    }

    #[test]
    fn test_evict_removes_from_cache() {
        let wasm = wat::parse_str(SIMPLE_WAT).expect("parse WAT");
        load_module("test-evict", &wasm).expect("load");
        assert!(get_cached_module("test-evict").is_some(), "should be in cache");
        evict_module("test-evict");
        assert!(get_cached_module("test-evict").is_none(), "should be evicted");
    }
}
