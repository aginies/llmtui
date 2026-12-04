//! Integration test: `/api/status` must report live context occupancy.
//!
//! The chat web reads `ctx_used` / `ctx_max` from `/api/status`. On current
//! llama-server builds `/metrics` exposes no KV-cache gauge (its
//! `n_tokens_max` is a high-watermark counter, not the window), so the values
//! have to come from `/slots`. This boots the real API proxy against a fake
//! backend and checks that the numbers follow the backend and never freeze.
use std::sync::Arc;
use std::sync::Mutex;

use llm_manager::backend::server::{SLOTS_CACHE_TTL, clear_slot_cache, get_slot_context};
use llm_manager::serve_api::{StartApiOptions, StreamSpeedTracker, WebSearchConfig, start_api_server};

/// The `/slots` answer is cached process-wide, so tests that assert on it must
/// not interleave (one test's `clear_slot_cache` would invalidate another's).
static TEST_LOCK: std::sync::LazyLock<tokio::sync::Mutex<()>> =
    std::sync::LazyLock::new(|| tokio::sync::Mutex::new(()));

#[derive(Default)]
struct Backend {
    /// (n_prompt_tokens, n_decoded) for the single slot; `None` = /slots 501.
    slot: Option<(u32, u32)>,
    /// Size of the slot window reported by /slots.
    n_ctx: u32,
    /// Number of `GET /slots` requests actually served (cache verification).
    slot_hits: u32,
    /// Slots the server reports (`--parallel N`); 0 = one slot.
    parallel: u32,
}

async fn fake_backend() -> (u16, Arc<Mutex<Backend>>) {
    use axum::routing::get;
    let state = Arc::new(Mutex::new(Backend::default()));
    let s1 = state.clone();
    let s2 = state.clone();
    let app = axum::Router::new()
        .route(
            "/metrics",
            get(|| async {
                // Modern payload: throughput only, no KV-cache gauge.
                "# HELP llamacpp:predicted_tokens_seconds\n\
                 llamacpp:predicted_tokens_seconds 42.0\n\
                 llamacpp:prompt_tokens_seconds 100.0\n\
                 llamacpp:n_tokens_max 999\n"
                    .to_string()
            })
        )
        .route(
            "/slots",
            get(move || {
                let s = s1.clone();
                async move {
                    let mut b = s.lock().unwrap();
                    b.slot_hits += 1;
                    match b.slot {
                        Some((prompt, decoded)) => {
                            // One entry per slot, as a --parallel server does: each
                            // reports its own window; only the first is busy.
                            let n = b.parallel.max(1);
                            let slots: Vec<serde_json::Value> = (0..n)
                                .map(|i| {
                                    let (p, d) = if i == 0 { (prompt, decoded) } else { (0, 0) };
                                    serde_json::json!({
                                        "id": i,
                                        "n_ctx": b.n_ctx,
                                        "is_processing": i == 0,
                                        "n_prompt_tokens": p,
                                        "next_token": [{ "n_decoded": d }],
                                    })
                                })
                                .collect();
                            axum::Json(serde_json::json!(slots))
                        }
                        None => axum::Json(serde_json::json!({
                            "error": { "code": 501, "message": "slots disabled" }
                        })),
                    }
                }
            }),
        )
        .route("/models", get(move || async { axum::Json(serde_json::json!({ "data": [] })) }))
        .with_state(s2);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (port, state)
}

async fn boot_api(
    backend_port: u16,
    effective_ctx: u32,
) -> (
    std::net::SocketAddr,
    tokio::task::JoinHandle<()>,
    tokio::sync::watch::Sender<bool>,
) {
    let port = {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        l.local_addr().unwrap().port()
    };
    let addr: std::net::SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
    let (tx, rx) = tokio::sync::watch::channel(false);
    let handle = tokio::spawn(async move {
        let _ = start_api_server(StartApiOptions {
            addr,
            api_key: None,
            server_port: backend_port,
            model_name: "test-model".to_string(),
            pid: 1,
            shutdown_rx: rx,
            host: "127.0.0.1".to_string(),
            tls_config: None,
            system_prompt_preset_name: String::new(),
            web_search_config: Arc::new(std::sync::RwLock::new(WebSearchConfig {
                engine: String::new(),
                engine_url: String::new(),
                enabled: false,
                api_key: None,
            })),
            log_callback: Arc::new(Mutex::new(None)),
            log_rx: None,
            ws_port: 0,
            ws_auth: None,
            effective_ctx,
            chat_ui_enabled: false,
            transfer_enabled: false,
            speed_tracker: Arc::new(Mutex::new(StreamSpeedTracker::default())),
        })
        .await;
    });
    for _ in 0..100 {
        if tokio::net::TcpStream::connect(addr).await.is_ok() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    (addr, handle, tx)
}

async fn status_ctx(addr: std::net::SocketAddr) -> (u32, u32) {
    let v: serde_json::Value = reqwest::Client::new()
        .get(format!("http://{addr}/api/status"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let m = &v["metrics"];
    (
        m["ctx_used"].as_u64().unwrap_or(999_999) as u32,
        m["ctx_max"].as_u64().unwrap_or(999_999) as u32,
    )
}

/// Context usage must track the backend instead of freezing, and the window
/// must be the one the running model reports (not the proxy's start-up value).
#[tokio::test]
async fn api_status_reports_live_context_from_slots() {
    let _guard = TEST_LOCK.lock().await;
    clear_slot_cache();
    let (backend_port, backend) = fake_backend().await;
    // Deliberately stale: the proxy was started for a different context size.
    let (addr, handle, _keep) = boot_api(backend_port, 4096).await;

    backend.lock().unwrap().slot = Some((100, 0));
    backend.lock().unwrap().n_ctx = 16384;
    assert_eq!(
        status_ctx(addr).await,
        (100, 16384),
        "first request: live window from /slots, used = prompt tokens"
    );

    // Same conversation grows: prompt + generated.
    backend.lock().unwrap().slot = Some((1200, 300));
    clear_slot_cache(); // as if the 3 s TTL had elapsed
    assert_eq!(
        status_ctx(addr).await,
        (1500, 16384),
        "context usage must follow the backend, not stay frozen"
    );

    // Window changes (different model / new settings): must be picked up.
    backend.lock().unwrap().n_ctx = 40960;
    backend.lock().unwrap().slot = Some((0, 0));
    clear_slot_cache();
    assert_eq!(
        status_ctx(addr).await,
        (0, 40960),
        "context size must follow the running model"
    );

    handle.abort();
}

/// Several pollers (TUI metrics task + every open chat page) must not each hit
/// `/slots`: one answer serves them all for `SLOTS_CACHE_TTL`.
#[tokio::test]
async fn slot_context_is_cached_for_its_ttl() {
    let _guard = TEST_LOCK.lock().await;
    clear_slot_cache();
    let (port, backend) = fake_backend().await;
    {
        let mut b = backend.lock().unwrap();
        b.slot = Some((100, 0));
        b.n_ctx = 4096;
    }

    let first = get_slot_context("127.0.0.1", port).await.unwrap();
    assert_eq!((first.used, first.max), (100, 4096));

    // Backend moves on, but within the TTL the cached answer is reused.
    backend.lock().unwrap().slot = Some((900, 0));
    let cached = get_slot_context("127.0.0.1", port).await.unwrap();
    assert_eq!((cached.used, cached.max), (100, 4096), "served from cache");
    assert_eq!(backend.lock().unwrap().slot_hits, 1, "only one request");

    // After the TTL (simulated) the fresh value is fetched.
    assert!(SLOTS_CACHE_TTL >= std::time::Duration::from_secs(1));
    clear_slot_cache();
    let fresh = get_slot_context("127.0.0.1", port).await.unwrap();
    assert_eq!((fresh.used, fresh.max), (900, 4096));
    assert_eq!(backend.lock().unwrap().slot_hits, 2);
}

/// Regression for the 4-slot case: `--parallel 4` must not multiply the
/// context. Users saw `Context: 3193/507904 (1%)` (4 x 126976) instead of
/// `3193/126976`.
#[tokio::test]
async fn api_status_reports_one_window_with_parallel_slots() {
    let _guard = TEST_LOCK.lock().await;
    clear_slot_cache();
    let (backend_port, backend) = fake_backend().await;
    let (addr, handle, _keep) = boot_api(backend_port, 126976).await;
    {
        let mut b = backend.lock().unwrap();
        b.parallel = 4;
        b.n_ctx = 126976;
        b.slot = Some((3000, 193));
    }
    assert_eq!(
        status_ctx(addr).await,
        (3193, 126976),
        "one slot's window and the busiest slot's usage, not the 4x pool"
    );
    handle.abort();
}

/// With `--no-slots` the proxy falls back to the context length it knows.
#[tokio::test]
async fn api_status_falls_back_when_slots_unavailable() {
    let _guard = TEST_LOCK.lock().await;
    clear_slot_cache();
    let (backend_port, backend) = fake_backend().await;
    let (addr, handle, _keep) = boot_api(backend_port, 8192).await;

    backend.lock().unwrap().slot = None; // /slots disabled
    let (_, ctx_max) = status_ctx(addr).await;
    assert_eq!(ctx_max, 8192, "fallback to the configured context length");

    handle.abort();
}
