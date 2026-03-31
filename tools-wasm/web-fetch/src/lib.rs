//! web-fetch WASM tool
//!
//! Sends HTTP GET requests via Host Function to a URL, returns response body.
//! Build command: cargo build --target wasm32-wasip1 --release
//! Output: target/wasm32-wasip1/release/web_fetch.wasm
//!
//! Host Functions (provided by cloudclaw-gateway WasmSandbox):
//! - cloudclaw::validate_http_url(url_ptr: i32, url_len: i32) -> i32
//!   Returns 1 = allowed, 0 = denied (not in allowlist)
//! - cloudclaw::http_get(url_ptr: i32, url_len: i32, out_ptr: i32, out_len: i32) -> i64
//!   Issues HTTP GET, writes result to out_ptr memory, returns actual bytes (-1 = error)

// Tool arguments/results are exchanged with the Host via WASM linear memory.
// M2: simplified implementation — establishes interface framework only; M3 adds real HTTP.

extern "C" {
    fn validate_http_url(url_ptr: i32, url_len: i32) -> i32;
}

/// Tool entry point (called by WasmSandbox).
/// Arguments: args_ptr/args_len point to JSON string {"url": "https://..."}
/// Returns: packed i64 where high 32 bits = ptr to JSON result, low 32 bits = length
#[no_mangle]
pub extern "C" fn execute(_args_ptr: i32, _args_len: i32) -> i64 {
    // M2 stub: return static response to verify tool interface works with sandbox
    let response = b"{\"status\":200,\"body\":\"web-fetch M2 stub\"}";
    let ptr = response.as_ptr() as i64;
    let len = response.len() as i64;
    // Pack pointer and length into i64 (high 32 bits = ptr, low 32 bits = len)
    (ptr << 32) | len
}
