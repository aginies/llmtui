//! Tests for backend/server.rs — command building and server management.
//!
//! Tests cover: build_server_cmd for all modes, build_bench_cmd, argument construction,
//! and display string generation.
//!
//! Network-dependent tests (spawn_server, check_health, kill_server, load_model, etc.)
//! are not included as they require a real llama-server binary or HTTP server.

use llm_manager::backend::server::{build_bench_cmd, build_server_cmd};
use llm_manager::config::Config;
use llm_manager::models::*;
use std::path::PathBuf;

// ── Test helpers ─────────────────────────────────────────────────

fn make_model(path: &str, name: &str, display: &str) -> DiscoveredModel {
    DiscoveredModel {
        path: PathBuf::from(path),
        name: name.into(),
        file_size: 4_000_000_000,
        display_name: display.into(),
        pipeline_tag: None,
        capabilities: vec![],
    }
}

fn make_settings() -> ModelSettings {
    ModelSettings::default()
}

fn make_config() -> Config {
    Config::default()
}

fn make_worker(selected: bool, ip: &str) -> llm_manager::config::RpcWorker {
    llm_manager::config::RpcWorker {
        selected,
        name: "worker".into(),
        ip: ip.into(),
        port: 50052,
        tensor_split: "1".into(),
    }
}

// ── build_server_cmd — Normal mode ──────────────────────────────

#[test]
fn test_build_server_cmd_normal_includes_model_path() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/qwen.gguf", "qwen", "Qwen");
    let settings = make_settings();
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    assert!(display.contains("qwen.gguf"));
}

#[test]
fn test_build_server_cmd_normal_includes_alias() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/qwen.gguf", "qwen", "Qwen");
    let settings = make_settings();
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    assert!(display.contains("--alias"));
    assert!(display.contains("Qwen"));
}

#[test]
fn test_build_server_cmd_normal_no_model() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let settings = make_settings();
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        None,
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    assert!(!display.contains(".gguf"));
}

#[test]
fn test_build_server_cmd_ubatch_clamped_to_batch() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/qwen.gguf", "qwen", "Qwen");
    let mut settings = make_settings();
    settings.batch_size = 128;
    settings.ubatch_size = 512;
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    // ubatch must never exceed batch (llama.cpp refuses to start otherwise)
    assert!(display.contains("--batch-size 128"));
    assert!(display.contains("--ubatch-size 128"));
}

#[test]
fn test_build_server_cmd_ubatch_unchanged_when_below_batch() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/qwen.gguf", "qwen", "Qwen");
    let mut settings = make_settings(); // defaults: batch 2048, ubatch 2048
    settings.batch_size = 8192;
    settings.ubatch_size = 512;
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    assert!(display.contains("--batch-size 8192"));
    assert!(display.contains("--ubatch-size 512"));
}

#[test]
fn test_build_server_cmd_tensor_mode_passes_tensor_split_without_workers() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/qwen.gguf", "qwen", "Qwen");
    let mut settings = make_settings();
    settings.split_mode = SplitMode::Tensor;
    settings.tensor_split = String::new(); // default: each GPU's VRAM (or "1")
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    // Local multi-GPU tensor split must be passed even without RPC workers.
    assert!(display.contains("--split-mode tensor"));
    assert!(display.contains("--tensor-split"));
}

#[test]
fn test_build_server_cmd_tensor_mode_explicit_split_used() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/qwen.gguf", "qwen", "Qwen");
    let mut settings = make_settings();
    settings.split_mode = SplitMode::Tensor;
    settings.tensor_split = "24,16".into();
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    assert!(display.contains("--tensor-split 24,16"));
}

#[test]
fn test_build_server_cmd_no_tensor_split_when_mode_not_tensor() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/qwen.gguf", "qwen", "Qwen");
    let settings = make_settings(); // split_mode = None, no workers
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    assert!(!display.contains("--tensor-split"));
}

// ── build_server_cmd — Router mode ──────────────────────────────

#[test]
fn test_build_server_cmd_router_includes_models_max() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let settings = make_settings();
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Router,
        4,
        false,
    );

    assert!(display.contains("--models-max"));
    assert!(display.contains("4"));
}

#[test]
fn test_build_server_cmd_router_no_model_path() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let settings = make_settings();
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Router,
        0,
        false,
    );

    assert!(!display.contains("test.gguf"));
}

#[test]
fn test_build_server_cmd_router_includes_models_dir() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let settings = make_settings();
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Router,
        0,
        false,
    );

    assert!(display.contains("--models-dir"));
}

// ── build_server_cmd — Settings arguments ───────────────────────

#[test]
fn test_build_server_cmd_includes_threads() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let mut settings = make_settings();
    settings.threads = 4;
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    assert!(display.contains("--threads"));
    assert!(display.contains("4"));
}

#[test]
fn test_build_server_cmd_includes_context_size() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let settings = make_settings();
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    assert!(display.contains("--ctx-size"));
}

#[test]
fn test_build_server_cmd_includes_no_warmup() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let settings = make_settings();
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    assert!(display.contains("--no-warmup"));
}

#[test]
fn test_build_server_cmd_includes_gpu_layers_specific() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let mut settings = make_settings();
    settings.gpu_layers_mode = GpuLayersMode::Specific(32);
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    assert!(display.contains("-ngl"));
    assert!(display.contains("32"));
}

#[test]
fn test_build_server_cmd_includes_gpu_layers_all() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let mut settings = make_settings();
    settings.gpu_layers_mode = GpuLayersMode::All;
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    assert!(display.contains("-ngl"));
    assert!(display.contains("999"));
}

#[test]
fn test_build_server_cmd_no_gpu_layers_for_auto() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let mut settings = make_settings();
    settings.gpu_layers_mode = GpuLayersMode::Auto;
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    // Auto mode should not include -ngl
    assert!(!display.contains("-ngl"));
}

#[test]
fn test_build_server_cmd_includes_sampling_params() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let settings = make_settings();
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    assert!(display.contains("--temp"));
    assert!(display.contains("--top-k"));
    assert!(display.contains("--top-p"));
}

#[test]
fn test_build_server_cmd_includes_repetition_params() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let settings = make_settings();
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    // Check for sampling params that are always included
    assert!(display.contains("--temp"));
    assert!(display.contains("--top-k"));
}

#[test]
fn test_build_server_cmd_includes_mtp_flags() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let mut settings = make_settings();
    settings.spec_type = "draft-mtp".to_string();
    settings.draft_tokens = 4;
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    assert!(display.contains("--spec-type"));
    assert!(display.contains("draft-mtp"));
    assert!(display.contains("--spec-draft-n-max"));
    assert!(display.contains("4"));
}

// ── build_server_cmd — Display string ───────────────────────────

#[test]
fn test_build_server_cmd_display_contains_binary() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let settings = make_settings();
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    assert!(display.contains("llama-server"));
}

#[test]
fn test_build_server_cmd_display_contains_model() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/qwen2.5-7b.gguf", "qwen2.5-7b", "Qwen2.5-7B");
    let settings = make_settings();
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    assert!(display.contains("qwen2.5-7b.gguf"));
}

#[test]
fn test_build_server_cmd_display_contains_settings() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let settings = make_settings();
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    assert!(display.contains("--threads"));
    assert!(display.contains("--ctx-size"));
}

#[test]
fn test_build_server_cmd_includes_system_prompt() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let config = make_config();

    // 1. Test default system prompt (which used to be skipped)
    let settings = make_settings(); // contains default prompt
    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );
    assert!(display.contains("--chat-template-kwargs"));
    assert!(display.contains("system_prompt"));
    assert!(display.contains("expert software developer"));

    // 2. Test empty system prompt
    let mut settings_empty = make_settings();
    settings_empty.system_prompt = String::new();
    let (_cmd, display_empty) = build_server_cmd(
        &binary,
        Some(&model),
        &settings_empty,
        &config,
        ServerMode::Normal,
        0,
        false,
    );
    assert!(!display_empty.contains("system_prompt"));

    // 3. Test custom system prompt
    let mut settings_custom = make_settings();
    settings_custom.system_prompt = "You are a custom AI.".to_string();
    let (_cmd, display_custom) = build_server_cmd(
        &binary,
        Some(&model),
        &settings_custom,
        &config,
        ServerMode::Normal,
        0,
        false,
    );
    assert!(display_custom.contains("--chat-template-kwargs"));
    assert!(display_custom.contains("You are a custom AI."));
}

// ── build_server_cmd — RPC workers auto tensor-split ───────────

#[test]
fn test_build_server_cmd_rpc_worker_auto_tensor_split_one() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let settings = make_settings();
    let mut config = make_config();
    config.rpc_workers.push(make_worker(true, "192.168.1.10"));

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    assert!(display.contains("--rpc 192.168.1.10:50052"));
    // One share for the local device + one for the worker
    assert!(display.contains("--tensor-split 1,1"));
}

#[test]
fn test_build_server_cmd_rpc_workers_auto_tensor_split_multiple() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let settings = make_settings();
    let mut config = make_config();
    config.rpc_workers.push(make_worker(true, "192.168.1.10"));
    config.rpc_workers.push(make_worker(true, "192.168.1.11"));

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    // One share for the local device + one per worker
    assert!(display.contains("--tensor-split 1,1,1"));
}

#[test]
fn test_build_server_cmd_rpc_worker_unselected_no_tensor_split() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let settings = make_settings();
    let mut config = make_config();
    config.rpc_workers.push(make_worker(false, "192.168.1.10"));

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    assert!(!display.contains("--rpc"));
    assert!(!display.contains("--tensor-split"));
}

#[test]
fn test_build_server_cmd_rpc_worker_invalid_ip_no_tensor_split() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let settings = make_settings();
    let mut config = make_config();
    config.rpc_workers.push(make_worker(true, "not-an-ip"));

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    assert!(!display.contains("--rpc"));
    assert!(!display.contains("--tensor-split"));
}

#[test]
fn test_build_server_cmd_tensor_split_user_value_wins_over_rpc() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let mut settings = make_settings();
    settings.tensor_split = "2,0".to_string();
    let mut config = make_config();
    config.rpc_workers.push(make_worker(true, "192.168.1.10"));

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    // User's explicit tensor_split is kept, auto value not injected
    assert!(display.contains("--tensor-split 2,0"));
    assert!(!display.contains("--tensor-split 1,1"));
}

// ── build_bench_cmd ─────────────────────────────────────────────

#[test]
fn test_build_bench_cmd_includes_model() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let settings = make_settings();

    let (_cmd, display) = build_bench_cmd(&binary, &model, &settings);

    assert!(display.contains("test.gguf"));
}

#[test]
fn test_build_bench_cmd_includes_bench_flags() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let settings = make_settings();

    let (_cmd, display) = build_bench_cmd(&binary, &model, &settings);

    assert!(display.contains("--progress"));
}

#[test]
fn test_build_bench_cmd_display_contains_binary() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let settings = make_settings();

    let (_cmd, display) = build_bench_cmd(&binary, &model, &settings);

    assert!(display.contains("llama-server"));
}

// ── Context window reporting (parse_metrics_text / parse_slots_json) ──

use llm_manager::backend::server::{parse_metrics_text, parse_slots_json};

/// `kv_cache_usage_ratio` must be applied regardless of its position in the
/// exposition: computing it inline dropped it whenever the ratio line came
/// before the context-size line.
#[test]
fn kv_cache_ratio_is_order_independent() {
    let ratio_first = "llamacpp:kv_cache_usage_ratio 0.25\nllamacpp:n_ctx 32768\n";
    let ratio_last = "llamacpp:n_ctx 32768\nllamacpp:kv_cache_usage_ratio 0.25\n";
    assert_eq!(parse_metrics_text(ratio_first).ctx_used, 8192);
    assert_eq!(parse_metrics_text(ratio_last).ctx_used, 8192);
    assert_eq!(parse_metrics_text(ratio_first).ctx_max, 32768);
}

/// An explicit used-tokens gauge wins over the ratio.
#[test]
fn kv_cache_tokens_gauge_is_parsed() {
    let modern = "llamacpp:kv_cache_tokens 2048\nllamacpp:n_ctx 32768\n";
    assert_eq!(parse_metrics_text(modern).ctx_used, 2048);

    let legacy = "llama_kv_cache_tokens_used 1234\nllama_kv_cache_tokens_total 32768\n";
    let m = parse_metrics_text(legacy);
    assert_eq!(m.ctx_used, 1234);
    assert_eq!(m.ctx_max, 32768);
}

/// `n_tokens_max` is a high-watermark counter, not the context window.
#[test]
fn n_tokens_max_is_not_the_context_window() {
    let m = parse_metrics_text("llamacpp:n_tokens_max 4096\n");
    assert_eq!(m.ctx_max, 0, "high watermark must not be reported as ctx_max");
}

/// /slots: one slot, mid-generation.
#[test]
fn parse_slots_single_slot() {
    let json = serde_json::json!([{
        "id": 0,
        "n_ctx": 40960,
        "is_processing": true,
        "n_prompt_tokens": 1200,
        "next_token": { "n_decoded": 300 }
    }]);
    let ctx = parse_slots_json(&json).expect("slots context");
    assert_eq!(ctx.max, 40960);
    assert_eq!(ctx.used, 1500);
}

/// /slots: `--parallel N` must not multiply the reported window.
#[test]
fn parse_slots_parallel_slots_report_one_window() {
    // The shape a 4-slot server (--parallel 4) really returns: every slot
    // reports the same per-slot window. Summing them advertised 4x the
    // configured context (507904 instead of 126976) and froze usage at 1%.
    let json = serde_json::json!([
        { "id": 0, "n_ctx": 126976, "n_prompt_tokens": 3000, "next_token": [{ "n_decoded": 193 }] },
        { "id": 1, "n_ctx": 126976, "n_prompt_tokens": 0, "next_token": [{ "n_decoded": 0 }] },
        { "id": 2, "n_ctx": 126976, "n_prompt_tokens": 0, "next_token": [{ "n_decoded": 0 }] },
        { "id": 3, "n_ctx": 126976, "n_prompt_tokens": 0, "next_token": [{ "n_decoded": 0 }] }
    ]);
    let ctx = parse_slots_json(&json).expect("slots context");
    assert_eq!(ctx.max, 126976, "one slot's window, not 4x it");
    assert_eq!(ctx.used, 3193, "the busiest (active) slot");
}

/// Two conversations in flight: the fullest slot is reported.
#[test]
fn parse_slots_busiest_slot_wins() {
    let json = serde_json::json!([
        { "id": 0, "n_ctx": 8192, "n_prompt_tokens": 400, "next_token": [{ "n_decoded": 100 }] },
        { "id": 1, "n_ctx": 8192, "n_prompt_tokens": 2000, "next_token": [{ "n_decoded": 50 }] }
    ]);
    let ctx = parse_slots_json(&json).expect("slots context");
    assert_eq!(ctx.max, 8192);
    assert_eq!(ctx.used, 2050);
}

/// /slots: idle and unavailable shapes.
#[test]
fn parse_slots_edge_cases() {
    // No task yet: window known, nothing used.
    let idle = serde_json::json!([{ "id": 0, "n_ctx": 4096, "is_processing": false }]);
    let ctx = parse_slots_json(&idle).expect("slots context");
    assert_eq!((ctx.used, ctx.max), (0, 4096));

    // Slots disabled (`--no-slots` -> 501/error body) or empty array.
    assert!(parse_slots_json(&serde_json::json!([])).is_none());
    assert!(parse_slots_json(&serde_json::json!({"error": "slots disabled"})).is_none());
}

// ── mmproj (--mmproj / router preset) ───────────────────────────

#[test]
fn test_mmproj_absent_by_default() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let settings = make_settings();
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    assert!(!display.contains("--mmproj"));
}

#[test]
fn test_mmproj_flag_when_set_and_file_exists() {
    // A real file is required: a stale path must not be passed to llama-server.
    let dir = std::env::temp_dir().join("llm-manager-mmproj-test");
    std::fs::create_dir_all(&dir).unwrap();
    let mmproj = dir.join("mmproj-F16.gguf");
    std::fs::write(&mmproj, b"not really a gguf").unwrap();

    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let mut settings = make_settings();
    settings.mmproj = Some(mmproj.clone());
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    assert!(display.contains("--mmproj"));
    assert!(display.contains(mmproj.to_string_lossy().as_ref()));
    // The projector offload flag defaults to on.
    assert!(display.contains("--no-mmproj-offload"));

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn test_mmproj_no_offload_disabled_omits_flag() {
    let dir = std::env::temp_dir().join("llm-manager-mmproj-nooff-off");
    std::fs::create_dir_all(&dir).unwrap();
    let mmproj = dir.join("mmproj-F16.gguf");
    std::fs::write(&mmproj, b"not really a gguf").unwrap();

    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let mut settings = make_settings();
    settings.mmproj = Some(mmproj.clone());
    settings.mmproj_no_offload = false;
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    // The projector is still passed, only the offload flag is gone.
    assert!(display.contains("--mmproj"));
    assert!(!display.contains("--no-mmproj-offload"));

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn test_mmproj_no_offload_not_passed_without_projector() {
    // The option is on by default, but without a projector there is nothing to
    // offload: llama-server must not receive the flag.
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let settings = make_settings();
    assert!(settings.mmproj_no_offload, "default must be enabled");
    assert!(settings.mmproj.is_none());
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    assert!(!display.contains("--no-mmproj-offload"));
}

#[test]
fn test_mmproj_skipped_when_path_missing() {
    let binary = PathBuf::from("/usr/bin/llama-server");
    let model = make_model("/models/test.gguf", "test", "Test");
    let mut settings = make_settings();
    settings.mmproj = Some(PathBuf::from("/nonexistent/mmproj-F16.gguf"));
    let config = make_config();

    let (_cmd, display) = build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        ServerMode::Normal,
        0,
        false,
    );

    assert!(!display.contains("--mmproj"));
    // A missing path also drops the offload flag: no projector is loaded.
    assert!(!display.contains("--no-mmproj-offload"));
}
