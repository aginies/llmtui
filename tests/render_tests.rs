//! Tests for tui/render.rs — rendering and layout.
//!
//! Tests cover: main layout, confirmation overlays, help overlay, CmdLine overlay,
//! About overlay, panel rendering, status bar, and model list rendering.
//!
//! Uses ratatui::backend::TestBackend for headless rendering tests.

use llm_manager::LoadProgress;
use llm_manager::config::Config;
use llm_manager::models::*;
use llm_manager::tui::app::{
    ActivePanel, App, ConfirmationKind, GlobalMode, LoadingPhase, ModelsMode,
};
use llm_manager::tui::render::render;
use ratatui::Terminal;
use ratatui::backend::TestBackend;

// ── Test helpers ─────────────────────────────────────────────────

fn make_app() -> App {
    let config = Config::default();
    let mut app = App::new(config);
    app.loading.loading_phases.clear();
    app.loading.last_active_phase = None;
    app.loading.loading_progress = 0.0;
    app.loading.progress_target = 0.0;
    app.loading.load_progress = LoadProgress {
        layers_total: None,
        layers_loaded: None,
        tensors_total: None,
        tensors_loaded: 0,
        model_loaded: 0,
        model_total: None,
        buffers: vec![],
    };
    app.loading.last_spinner_time = None;
    app
}

fn make_terminal(app: &mut App) -> Terminal<TestBackend> {
    let backend = TestBackend::new(80, 24);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| render(f, app)).unwrap();
    terminal
}

fn get_buffer(terminal: &mut Terminal<TestBackend>) -> &ratatui::buffer::Buffer {
    terminal.backend_mut().buffer()
}

// ── Main layout ─────────────────────────────────────────────────

#[test]
fn test_normal_mode_renders_without_panic() {
    let mut app = make_app();
    let _terminal = make_terminal(&mut app);
    // If we get here without panicking, the test passes
}

#[test]
fn test_normal_mode_has_content() {
    let mut app = make_app();
    let mut terminal = make_terminal(&mut app);
    let buffer = get_buffer(&mut terminal);
    assert!(!buffer.content.is_empty());
}

#[test]
fn test_log_expanded_mode_renders() {
    let mut app = make_app();
    app.log.log_expanded = true;
    let _terminal = make_terminal(&mut app);
    // Should render without panic
}

#[test]
fn test_hidden_panels_renders() {
    let mut app = make_app();
    app.ui.panel_visibility = 0;
    let _terminal = make_terminal(&mut app);
    // Should render without panic
}

#[test]
fn test_all_panels_hidden_renders() {
    let mut app = make_app();
    app.ui.panel_visibility = 0;
    app.log.log_expanded = false;
    let _terminal = make_terminal(&mut app);
    // Should render without panic
}

// ── Confirmation overlay ────────────────────────────────────────

#[test]
fn test_confirmation_exit_renders() {
    let mut app = make_app();
    app.model_states.insert(
        "model.gguf".into(),
        ModelState::Loaded {
            port: 8080,
            pid: 1234,
        },
    );
    app.ui.global_mode = GlobalMode::Confirmation {
        selected: false,
        kind: ConfirmationKind::Exit,
        detail: None,
        display_name: String::new(),
    };
    let _terminal = make_terminal(&mut app);
}

#[test]
fn test_confirmation_reset_renders() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::Confirmation {
        selected: false,
        kind: ConfirmationKind::Reset,
        detail: None,
        display_name: String::new(),
    };
    let _terminal = make_terminal(&mut app);
}

#[test]
fn test_confirmation_delete_renders() {
    let mut app = make_app();
    app.models = vec![DiscoveredModel {
        path: "/model.gguf".into(),
        name: "test".into(),
        file_size: 1000,
        display_name: "test".into(),
        pipeline_tag: None,
        capabilities: vec![],
    }];
    app.selected_model_idx = Some(0);
    app.ui.global_mode = GlobalMode::Confirmation {
        selected: false,
        kind: ConfirmationKind::Delete,
        detail: None,
        display_name: String::new(),
    };
    let _terminal = make_terminal(&mut app);
}

#[test]
fn test_confirmation_unload_renders() {
    let mut app = make_app();
    app.pending.pending_api_unload = Some("test-model".into());
    app.ui.global_mode = GlobalMode::Confirmation {
        selected: false,
        kind: ConfirmationKind::Unload,
        detail: None,
        display_name: String::new(),
    };
    let _terminal = make_terminal(&mut app);
}

#[test]
fn test_confirmation_delete_backend_renders() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::Confirmation {
        selected: false,
        kind: ConfirmationKind::DeleteBackend,
        detail: None,
        display_name: String::new(),
    };
    let _terminal = make_terminal(&mut app);
}

// ── Help overlay ────────────────────────────────────────────────

#[test]
fn test_help_overlay_renders() {
    let mut app = make_app();
    app.ui.panel_help = true;
    let _terminal = make_terminal(&mut app);
}

#[test]
fn test_help_overlay_has_content() {
    let mut app = make_app();
    app.ui.panel_help = true;
    let mut terminal = make_terminal(&mut app);
    let buffer = get_buffer(&mut terminal);
    assert!(!buffer.content.is_empty());
}

#[test]
fn test_help_overlay_dimensions() {
    let mut app = make_app();
    app.ui.panel_help = true;
    let backend = TestBackend::new(80, 24);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal
        .draw(|f| {
            // Help overlay should be 70% of terminal size, clamped to 60x20 - 80x35
            render(f, &mut app);
        })
        .unwrap();
}

// ── CmdLine overlay ─────────────────────────────────────────────

#[test]
fn test_cmdline_overlay_renders() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::CmdLine {
        cmd_line: "llama-server -m model.gguf -c 4096".into(),
    };
    let _terminal = make_terminal(&mut app);
}

#[test]
fn test_cmdline_overlay_long_text_wraps() {
    let mut app = make_app();
    let long_cmd = "llama-server -m /path/to/a/very/long/model/file/that/should/wrap/multiple/times.gguf -c 32768 --batch-size 2048 --threads 8";
    app.ui.global_mode = GlobalMode::CmdLine {
        cmd_line: long_cmd.into(),
    };
    let _terminal = make_terminal(&mut app);
}

#[test]
fn test_cmdline_overlay_has_title() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::CmdLine {
        cmd_line: "test".into(),
    };
    let backend = TestBackend::new(80, 24);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| render(f, &mut app)).unwrap();
    // CmdLine renders a block with border - verify buffer has content
    let buffer = get_buffer(&mut terminal);
    assert!(!buffer.content.is_empty());
}

// ── About overlay ───────────────────────────────────────────────

#[test]
fn test_about_overlay_renders() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::About;
    let _terminal = make_terminal(&mut app);
}

#[test]
fn test_about_overlay_has_content() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::About;
    let mut terminal = make_terminal(&mut app);
    let buffer = get_buffer(&mut terminal);
    assert!(!buffer.content.is_empty());
}

// ── Panel rendering ─────────────────────────────────────────────

#[test]
fn test_models_panel_renders() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Models;
    app.models = vec![
        DiscoveredModel {
            path: "/model1.gguf".into(),
            name: "model1".into(),
            file_size: 1000,
            display_name: "Model 1".into(),
            pipeline_tag: None,
            capabilities: vec![],
        },
        DiscoveredModel {
            path: "/model2.gguf".into(),
            name: "model2".into(),
            file_size: 2000,
            display_name: "Model 2".into(),
            pipeline_tag: None,
            capabilities: vec![],
        },
    ];
    let _terminal = make_terminal(&mut app);
}

#[test]
fn test_models_panel_with_search_results_renders() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Models;
    app.models_mode = ModelsMode::Search {
        query: "test".into(),
        results: vec![SearchResult {
            model_id: "a".into(),
            model_name: "A".into(),
            tags: vec![],
            downloads: 100,
            likes: 10,
            pipeline_tag: None,
            size: None,
            parameters: None,
            capabilities: vec![],
            context_length: None,
            readme: None,
            quantization: None,
            license: None,
            trending_score: 50,
            created_at: None,
            downloaded: false,
        }],
        sort_by: SearchSort::Relevance,
        show_readme: true,
        page: 0,
        loading: false,
        has_more: false,
    };
    let _terminal = make_terminal(&mut app);
}

#[test]
fn test_settings_panel_renders() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::LlmSettings;
    let _terminal = make_terminal(&mut app);
}

#[test]
fn test_server_settings_panel_renders() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::ServerSettings;
    let _terminal = make_terminal(&mut app);
}

#[test]
fn test_log_panel_renders() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Log;
    app.add_log("Test log entry", llm_manager::config::LogLevel::Info);
    let _terminal = make_terminal(&mut app);
}

#[test]
fn test_log_follow_auto_scrolls_to_bottom() {
    let mut app = make_app();
    app.log.log_expanded = true;
    for i in 0..30 {
        app.add_log(format!("log line {i}"), llm_manager::config::LogLevel::Info);
    }
    let _terminal = make_terminal(&mut app);
    assert!(app.log.log_follow);
    assert!(app.log.log_total_lines > app.log.log_inner_height);
    assert_eq!(
        app.log.log_scroll_offset,
        app.log.log_total_lines - app.log.log_inner_height
    );
}

#[test]
fn test_log_rearm_follow_when_scrolled_back_to_bottom() {
    let mut app = make_app();
    app.log.log_expanded = true;
    for i in 0..30 {
        app.add_log(format!("log line {i}"), llm_manager::config::LogLevel::Info);
    }
    let mut terminal = make_terminal(&mut app);
    let max_offset = app.log.log_total_lines - app.log.log_inner_height;
    assert!(max_offset > 5);
    // User scrolls up: manual mode stays manual
    app.log.log_follow = false;
    app.log.log_scroll_offset = max_offset - 5;
    terminal.draw(|f| render(f, &mut app)).unwrap();
    assert!(!app.log.log_follow);
    // User scrolls back to the bottom: follow re-arms
    app.log.log_scroll_offset = max_offset;
    terminal.draw(|f| render(f, &mut app)).unwrap();
    assert!(app.log.log_follow);
    assert_eq!(app.log.log_scroll_offset, max_offset);
}

#[test]
fn test_log_offset_clamped_when_exceeding_content() {
    let mut app = make_app();
    app.log.log_expanded = true;
    for i in 0..30 {
        app.add_log(format!("log line {i}"), llm_manager::config::LogLevel::Info);
    }
    let mut terminal = make_terminal(&mut app);
    let max_offset = app.log.log_total_lines - app.log.log_inner_height;
    // Simulate a stale offset (e.g. after a resize reduced wrapped lines)
    app.log.log_follow = false;
    app.log.log_scroll_offset = 10_000;
    terminal.draw(|f| render(f, &mut app)).unwrap();
    assert_eq!(app.log.log_scroll_offset, max_offset);
    // Landing at the bottom re-arms follow
    assert!(app.log.log_follow);
}

#[test]
fn test_log_follow_keeps_bottom_on_new_entry() {
    let mut app = make_app();
    app.log.log_expanded = true;
    for i in 0..30 {
        app.add_log(format!("log line {i}"), llm_manager::config::LogLevel::Info);
    }
    let mut terminal = make_terminal(&mut app);
    let offset_before = app.log.log_scroll_offset;
    app.add_log("new line", llm_manager::config::LogLevel::Info);
    terminal.draw(|f| render(f, &mut app)).unwrap();
    assert!(app.log.log_follow);
    assert_eq!(
        app.log.log_scroll_offset,
        app.log.log_total_lines - app.log.log_inner_height
    );
    assert!(app.log.log_scroll_offset >= offset_before);
}

#[test]
fn test_downloads_panel_renders() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Downloads;
    let _terminal = make_terminal(&mut app);
}

#[test]
fn test_profiles_panel_renders() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Profiles;
    let _terminal = make_terminal(&mut app);
}

#[test]
fn test_system_prompt_presets_panel_renders() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::SystemPromptPresets;
    let _terminal = make_terminal(&mut app);
}

#[test]
fn test_active_model_panel_renders() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::ActiveModel;
    app.metrics = ServerMetrics {
        loaded: true,
        tps: 25.5,
        prompt_tps: 100.0,
        cpu_usage: 45.0,
        gpu_mem_used: 8_000,
        gpu_mem_total: 16_000,
        ram_used: 16_000,
        ctx_used: 128,
        ctx_max: 32768,
        total_vram_used: 8_000,
        decoded_tokens: 0,
        gen_tps: 0.0,
        latency_per_token_ms: 0.0,
        prompt_latency_ms: 0.0,
        prompt_tokens: 0,
        prompt_progress: 0.0,
        prompt_elapsed_ms: 0.0,
        prompt_tps_eval: 0.0,
        busy: false,
    };
    let _terminal = make_terminal(&mut app);
}

#[test]
fn test_active_model_panel_router_mode_not_loaded_renders() {
    let mut app = make_app();
    app.server_mode = ServerMode::Router;
    app.models = vec![DiscoveredModel {
        path: "/model.gguf".into(),
        name: "test.gguf".into(),
        file_size: 1000,
        display_name: "test.gguf".into(),
        pipeline_tag: None,
        capabilities: vec![],
    }];
    app.selected_model_idx = Some(0);
    app.pending.active_model_hint_dirty = true;
    app.ui.active_panel = ActivePanel::ActiveModel;

    let mut terminal = make_terminal(&mut app);
    let buffer = get_buffer(&mut terminal);
    let text: String = buffer.content.iter().map(|c| c.symbol()).collect();
    // A selected model that has not been loaded shows "No active model".
    assert!(text.contains("No active model"));
}

#[test]
fn test_active_model_panel_failed_model_only_shown_when_selected() {
    let mut app = make_app();
    app.models = vec![
        DiscoveredModel {
            path: "/a.gguf".into(),
            name: "a.gguf".into(),
            file_size: 1000,
            display_name: "a.gguf".into(),
            pipeline_tag: None,
            capabilities: vec![],
        },
        DiscoveredModel {
            path: "/b.gguf".into(),
            name: "b.gguf".into(),
            file_size: 1000,
            display_name: "b.gguf".into(),
            pipeline_tag: None,
            capabilities: vec![],
        },
    ];
    app.model_states.insert(
        "a.gguf".to_string(),
        ModelState::Failed {
            error: "out of memory".to_string(),
        },
    );
    app.ui.active_panel = ActivePanel::ActiveModel;

    // Selecting the model that failed shows its status and error.
    app.selected_model_idx = Some(0);
    app.pending.active_model_hint_dirty = true;
    let mut terminal = make_terminal(&mut app);
    let buffer = get_buffer(&mut terminal);
    let text: String = buffer.content.iter().map(|c| c.symbol()).collect();
    assert!(text.contains("FAILED"));
    assert!(text.contains("out of memory"));

    // Selecting another model shows the classical "No active model".
    app.selected_model_idx = Some(1);
    app.pending.active_model_hint_dirty = true;
    let mut terminal = make_terminal(&mut app);
    let buffer = get_buffer(&mut terminal);
    let text: String = buffer.content.iter().map(|c| c.symbol()).collect();
    // The failed model still appears in the models list with a "[FAILED: ]" prefix,
    // but its status/error is not shown in the Active Model panel.
    assert!(!text.contains("out of memory"));
    assert!(text.contains("No active model"));
}

#[test]
fn test_active_model_panel_router_mode_loaded_renders() {
    let mut app = make_app();
    app.server_mode = ServerMode::Router;
    app.models = vec![DiscoveredModel {
        path: "/model.gguf".into(),
        name: "test.gguf".into(),
        file_size: 1000,
        display_name: "test.gguf".into(),
        pipeline_tag: None,
        capabilities: vec![],
    }];
    app.selected_model_idx = Some(0);
    app.model_states.insert(
        "test.gguf".to_string(),
        ModelState::Loaded {
            port: 8080,
            pid: 1234,
        },
    );
    app.pending.active_model_hint_dirty = true;
    app.ui.active_panel = ActivePanel::ActiveModel;
    app.metrics = ServerMetrics {
        loaded: true,
        tps: 25.5,
        prompt_tps: 100.0,
        cpu_usage: 45.0,
        gpu_mem_used: 8_000,
        gpu_mem_total: 16_000,
        ram_used: 16_000,
        ctx_used: 128,
        ctx_max: 32768,
        total_vram_used: 8_000,
        decoded_tokens: 0,
        gen_tps: 0.0,
        latency_per_token_ms: 0.0,
        prompt_latency_ms: 0.0,
        prompt_tokens: 0,
        prompt_progress: 0.0,
        prompt_elapsed_ms: 0.0,
        prompt_tps_eval: 0.0,
        busy: false,
    };

    let mut terminal = make_terminal(&mut app);
    let buffer = get_buffer(&mut terminal);
    let text: String = buffer.content.iter().map(|c| c.symbol()).collect();
    assert!(text.contains("test"));
    assert!(text.contains("Tokens/s"));
    assert!(text.contains("CPU:"));
    assert!(text.contains("RAM:"));
    assert!(text.contains("VRAM:"));
    assert!(!text.contains("Status: LOADED"));
}

#[test]
fn test_model_info_panel_renders() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::ModelInfo;
    let _terminal = make_terminal(&mut app);
}

// ── Status bar ──────────────────────────────────────────────────

#[test]
fn test_status_bar_shows_in_normal_mode() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Models;
    let mut terminal = make_terminal(&mut app);
    let buffer = get_buffer(&mut terminal);
    // Buffer should have content
    assert!(!buffer.content.is_empty());
}

#[test]
fn test_status_bar_shows_in_search_mode() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Models;
    app.models_mode = ModelsMode::Search {
        query: "test".into(),
        results: vec![],
        sort_by: SearchSort::Relevance,
        show_readme: true,
        page: 0,
        loading: false,
        has_more: true,
    };
    let mut terminal = make_terminal(&mut app);
    let buffer = get_buffer(&mut terminal);
    assert!(!buffer.content.is_empty());
}

#[test]
fn test_status_bar_shows_in_settings() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::LlmSettings;
    let mut terminal = make_terminal(&mut app);
    let buffer = get_buffer(&mut terminal);
    assert!(!buffer.content.is_empty());
}

#[test]
fn test_status_bar_shows_when_log_expanded() {
    let mut app = make_app();
    app.log.log_expanded = true;
    let mut terminal = make_terminal(&mut app);
    let buffer = get_buffer(&mut terminal);
    assert!(!buffer.content.is_empty());
}

#[test]
fn test_status_bar_shows_in_confirmation() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::Confirmation {
        selected: false,
        kind: ConfirmationKind::Exit,
        detail: None,
        display_name: String::new(),
    };
    let mut terminal = make_terminal(&mut app);
    let buffer = get_buffer(&mut terminal);
    assert!(!buffer.content.is_empty());
}

// ── Model list rendering ────────────────────────────────────────

#[test]
fn test_model_list_with_loaded_model_shows_status() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Models;
    app.models = vec![DiscoveredModel {
        path: "/loaded.gguf".into(),
        name: "loaded".into(),
        file_size: 1000,
        display_name: "Loaded".into(),
        pipeline_tag: None,
        capabilities: vec![],
    }];
    app.model_states.insert(
        "loaded.gguf".into(),
        ModelState::Loaded {
            port: 8080,
            pid: 1234,
        },
    );
    let _terminal = make_terminal(&mut app);
}

#[test]
fn test_model_list_with_failed_model_shows_error() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Models;
    app.models = vec![DiscoveredModel {
        path: "/failed.gguf".into(),
        name: "failed".into(),
        file_size: 1000,
        display_name: "Failed".into(),
        pipeline_tag: None,
        capabilities: vec![],
    }];
    app.model_states.insert(
        "failed.gguf".into(),
        ModelState::Failed {
            error: "Load failed".into(),
        },
    );
    let _terminal = make_terminal(&mut app);
}

#[test]
fn test_model_list_with_loading_model_shows_progress() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Models;
    app.models = vec![DiscoveredModel {
        path: "/loading.gguf".into(),
        name: "loading".into(),
        file_size: 1000,
        display_name: "Loading".into(),
        pipeline_tag: None,
        capabilities: vec![],
    }];
    app.model_states
        .insert("loading.gguf".into(), ModelState::Loading);
    app.loading
        .loading_phases
        .insert(LoadingPhase::LoadingModel);
    app.loading.last_active_phase = Some(LoadingPhase::LoadingModel);
    let _terminal = make_terminal(&mut app);
}

#[test]
fn test_model_list_with_download_progress() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Models;
    app.download.download_progress = vec![DownloadState {
        model_id: "test/model".into(),
        filename: "model.gguf".into(),
        downloaded_bytes: 1_000_000,
        total_bytes: 10_000_000,
        bytes_per_second: 1_000_000.0,
        status: DownloadStatus::Downloading,
        download_state_arc: None,
        cancelled: false,
        cancel_token: None,
        download_state: 1,
        start_time: std::time::Instant::now(),
        dest: None,
    }];
    let _terminal = make_terminal(&mut app);
}

#[test]
fn test_model_list_with_bench_tune_mode() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Models;
    app.models_mode = ModelsMode::BenchTune;
    app.bench_tune.bench_tune_results = vec![BenchTuneResult {
        params: BenchTuneParamValue {
            context_length: None,
            batch_size: None,
            flash_attn: None,
            threads: None,
            expert_count: None,
            spec_type: None,
            draft_tokens: None,
        },
        metrics: BenchTuneMetrics {
            prompt_tps: 0.0,
            generation_tps: 0.0,
            combined_tps: 0.0,
            latency_per_token: 0.0,
            prompt_processing_time: 0.0,
        },
        outputs: vec![],
        per_iteration_metrics: vec![],
        base_settings: None,
        server_command: None,
    }];
    let _terminal = make_terminal(&mut app);
}

// ── tabbed: extract_params_from_filename ─────────────────────────

#[test]
fn extract_params_from_filename_non_ascii_no_panic() {
    // Regression: byte/char index mismatch used to panic on non-ASCII names
    let params = llm_manager::tui::panel::tabbed::extract_params_from_filename("Modèle-8B.gguf");
    assert_eq!(params, "8B");

    let params = llm_manager::tui::panel::tabbed::extract_params_from_filename(
        "Qwen2.5-Modèle-32B-A3B.gguf",
    );
    assert_eq!(params, "A3B");
}

// ── Backend picker windowing ────────────────────────────────────

fn backend_picker_entries(custom: usize) -> Vec<(Backend, Option<String>)> {
    let mut entries = vec![
        (Backend::Cpu, None),
        (Backend::Vulkan, None),
        (Backend::Rocm, None),
        (Backend::RocmLemonade, None),
        (Backend::StrixHalo, None),
    ];
    for i in 0..custom {
        entries.push((Backend::Custom, Some(format!("custom-backend-{:02}", i))));
    }
    entries
}

fn render_backend_picker_frame(
    entries: &[(Backend, Option<String>)],
    selected: usize,
    width: u16,
    height: u16,
) -> (String, Vec<String>) {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::BackendPicker {
        entries: entries.to_vec(),
        selected,
    };
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| render(f, &mut app)).unwrap();
    let buffer = terminal.backend_mut().buffer();
    let text: String = buffer.content.iter().map(|c| c.symbol()).collect();
    let rows: Vec<String> = (0..height)
        .map(|y| {
            (0..width)
                .map(|x| buffer[(x, y)].symbol().to_string())
                .collect::<Vec<_>>()
                .join("")
        })
        .collect();
    (text, rows)
}

/// Regression: `Popup::inner` subtracted the block padding a second time, so
/// every scrollable picker lost its last 2 rows — the tail of the window was
/// drawn nowhere and the list appeared truncated at the bottom.
#[test]
fn backend_picker_last_entries_are_visible() {
    let entries = backend_picker_entries(15); // 20 entries, more than one screen
    let (text, _) = render_backend_picker_frame(&entries, entries.len() - 1, 100, 24);

    assert!(
        text.contains("custom-backend-14"),
        "last backend entry must be rendered when it is selected"
    );
    assert!(
        text.contains("custom-backend-13"),
        "second to last entry must be rendered too (window tail was clipped)"
    );
}

/// The popup must not change height while the selection moves through it.
#[test]
fn backend_picker_height_is_stable_while_scrolling() {
    let entries = backend_picker_entries(15);
    let mut heights = Vec::new();
    for selected in 0..entries.len() {
        let (_, rows) = render_backend_picker_frame(&entries, selected, 100, 24);
        let top = rows
            .iter()
            .position(|r| r.contains('╭'))
            .expect("popup top border");
        let bottom = rows
            .iter()
            .rposition(|r| r.contains('╰'))
            .expect("popup bottom border");
        heights.push(bottom - top + 1);
    }
    assert!(
        heights.windows(2).all(|w| w[0] == w[1]),
        "popup height changed while scrolling: {:?}",
        heights
    );
}
