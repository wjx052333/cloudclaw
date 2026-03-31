use std::sync::LazyLock;
use std::time::Duration;
use wasmtime::{Config, Engine};

/// Global shared wasmtime Engine (LazyLock for lazy initialization).
/// epoch_interruption = true enables epoch-based wall-clock timeout mechanism.
/// All Stores must reference this Engine.
pub static ENGINE: LazyLock<Engine> = LazyLock::new(|| {
    let mut cfg = Config::new();
    // Enable epoch interruption: works with store.set_epoch_deadline() for wall-clock timeout.
    // NOT fuel (instruction counting) — fuel doesn't bound wall-clock time.
    cfg.epoch_interruption(true);
    Engine::new(&cfg).expect("failed to create wasmtime Engine with epoch support")
});

/// Start epoch background thread (call once at Worker process startup).
/// Calls ENGINE.increment_epoch() every second.
/// Combined with store.set_epoch_deadline(30), implements 30s wall-clock timeout.
pub fn start_epoch_thread() {
    let engine = ENGINE.clone();  // Engine is Arc-wrapped; clone is cheap
    std::thread::Builder::new()
        .name("cloudclaw-epoch".to_string())
        .spawn(move || loop {
            std::thread::sleep(Duration::from_secs(1));
            engine.increment_epoch();
        })
        .expect("failed to spawn epoch thread");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_engine_initializes() {
        // Accessing ENGINE triggers LazyLock init — no panic = pass
        let _ = &*ENGINE;
    }

    #[test]
    fn test_epoch_increment_does_not_panic() {
        let _ = &*ENGINE;
        // increment_epoch is atomic — should always succeed
        ENGINE.increment_epoch();
        ENGINE.increment_epoch();
        ENGINE.increment_epoch();
    }

    #[test]
    fn test_start_epoch_thread_does_not_panic() {
        // Each call spawns a new thread — only call once in tests
        start_epoch_thread();
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}
