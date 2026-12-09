//! Tests for tui/event/ module — keyboard event handling.
//!
//! Tests cover: global shortcuts, confirmation dialogs, search mode, files mode,
//! settings panel, log panel, downloads panel, pickers, bench tune, and tags modal.
//!
//! Event handlers are async and call network functions (hub::search_models, etc.).
//! In tests we verify state transitions (pending_* fields) without executing network calls.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use llm_manager::LoadProgress;
use llm_manager::backend::server::ServerHandle;
use llm_manager::config::Config;
use llm_manager::models::*;
use llm_manager::tui::app::{
    ActivePanel, App, ConfirmationKind, GlobalMode, ListPicker, ListPickerEntry, ListPickerKind,
    ModelsMode,
};
use llm_manager::tui::event::handle_key;
use llm_manager::tui::i18n;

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

fn make_key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn make_key_with_mod(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
    KeyEvent::new(code, modifiers)
}

fn make_search_mode(app: &mut App) {
    app.models_mode = ModelsMode::Search {
        query: "test".into(),
        results: vec![],
        sort_by: SearchSort::Relevance,
        show_readme: true,
        page: 0,
        loading: false,
        has_more: true,
    };
    app.ui.active_panel = ActivePanel::Models;
}

fn make_files_mode(app: &mut App) {
    app.models_mode = ModelsMode::Files {
        model_id: "test/model".into(),
        files: vec![
            (
                "model-q4.gguf".into(),
                4_000_000_000,
                "https://example.com/q4".into(),
            ),
            (
                "model-q8.gguf".into(),
                8_000_000_000,
                "https://example.com/q8".into(),
            ),
        ],
        selected_idx: Some(0),
        previous_query: "test".into(),
        previous_results: vec![],
        selected_result: None,
    };
    app.ui.active_panel = ActivePanel::Models;
}

// ── Global shortcuts ────────────────────────────────────────────

#[tokio::test]
async fn test_ctrl_c_without_loaded_model_exits() {
    let mut app = make_app();
    let key = make_key_with_mod(KeyCode::Char('c'), KeyModifiers::CONTROL);
    handle_key(&mut app, key).await;
    assert!(!app.running);
}

#[tokio::test]
async fn test_ctrl_c_with_loaded_model_shows_confirmation() {
    let mut app = make_app();
    app.model_states.insert(
        "model.gguf".into(),
        ModelState::Loaded {
            port: 8080,
            pid: 1234,
        },
    );
    let key = make_key_with_mod(KeyCode::Char('c'), KeyModifiers::CONTROL);
    handle_key(&mut app, key).await;
    assert!(matches!(
        app.ui.global_mode,
        GlobalMode::Confirmation {
            kind: ConfirmationKind::Exit,
            ..
        }
    ));
}

#[tokio::test]
async fn test_ctrl_c_with_multiple_loaded_models_shows_confirmation() {
    let mut app = make_app();
    app.model_states.insert(
        "model1.gguf".into(),
        ModelState::Loaded {
            port: 8080,
            pid: 1234,
        },
    );
    app.model_states.insert(
        "model2.gguf".into(),
        ModelState::Loaded {
            port: 8081,
            pid: 1235,
        },
    );
    let key = make_key_with_mod(KeyCode::Char('c'), KeyModifiers::CONTROL);
    handle_key(&mut app, key).await;
    assert!(matches!(
        app.ui.global_mode,
        GlobalMode::Confirmation { .. }
    ));
}

#[tokio::test]
async fn test_tab_focus_next() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Models;
    let key = make_key(KeyCode::Tab);
    handle_key(&mut app, key).await;
}

#[tokio::test]
async fn test_shift_tab_focus_prev() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::LlmSettings;
    let key = make_key_with_mod(KeyCode::Tab, KeyModifiers::SHIFT);
    handle_key(&mut app, key).await;
}

#[tokio::test]
async fn test_ctrl_h_toggles_panel_help() {
    let mut app = make_app();
    assert!(!app.ui.panel_help);
    let key = make_key_with_mod(KeyCode::Char('h'), KeyModifiers::CONTROL);
    handle_key(&mut app, key).await;
    assert!(app.ui.panel_help);
    assert_eq!(app.ui.panel_help_offset, 0);
}

#[tokio::test]
async fn test_ctrl_h_toggles_panel_help_off() {
    let mut app = make_app();
    app.ui.panel_help = true;
    let key = make_key_with_mod(KeyCode::Char('h'), KeyModifiers::CONTROL);
    handle_key(&mut app, key).await;
    assert!(!app.ui.panel_help);
}

#[tokio::test]
async fn test_f1_switches_to_models_panel() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Log;
    let key = make_key(KeyCode::F(1));
    handle_key(&mut app, key).await;
    assert_eq!(app.ui.active_panel, ActivePanel::Models);
}

#[tokio::test]
async fn test_f2_switches_to_server_settings() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Models;
    // Hide panel 1 first so toggle turns it back on
    app.toggle_panel_visibility(1);
    let key = make_key(KeyCode::F(2));
    handle_key(&mut app, key).await;
    assert_eq!(app.ui.active_panel, ActivePanel::ServerSettings);
}

#[tokio::test]
async fn test_f3_switches_to_llm_settings() {
    let mut app = make_app();
    // Hide panel 3 first so focus turns it back on
    app.toggle_panel_visibility(3);
    let key = make_key(KeyCode::F(3));
    handle_key(&mut app, key).await;
    assert_eq!(app.ui.active_panel, ActivePanel::LlmSettings);
}

#[tokio::test]
async fn test_ctrl_f4_toggles_model_info() {
    let mut app = make_app();
    // Hide panel 2 first so toggle turns it back on
    app.toggle_panel_visibility(2);
    let key = make_key_with_mod(KeyCode::F(4), KeyModifiers::CONTROL);
    handle_key(&mut app, key).await;
    assert!(app.is_panel_visible(2));
}

#[tokio::test]
async fn test_ctrl_f3_toggles_llm_settings() {
    let mut app = make_app();
    // Hide panel 3 first so toggle turns it back on
    app.toggle_panel_visibility(3);
    let key = make_key_with_mod(KeyCode::F(3), KeyModifiers::CONTROL);
    handle_key(&mut app, key).await;
    assert!(app.is_panel_visible(3));
}

#[tokio::test]
async fn test_f5_toggles_panel() {
    let mut app = make_app();
    let key = make_key(KeyCode::F(5));
    handle_key(&mut app, key).await;
}

#[tokio::test]
async fn test_f6_switches_to_log() {
    let mut app = make_app();
    // Hide panel 5 first so toggle turns it back on
    app.toggle_panel_visibility(5);
    let key = make_key(KeyCode::F(6));
    handle_key(&mut app, key).await;
    assert_eq!(app.ui.active_panel, ActivePanel::Log);
}

#[tokio::test]
async fn test_shift_left_resizes_left_panel() {
    let mut app = make_app();
    app.ui.left_pct = 50;
    let key = make_key_with_mod(KeyCode::Left, KeyModifiers::SHIFT);
    handle_key(&mut app, key).await;
    assert_eq!(app.ui.left_pct, 49);
}

#[tokio::test]
async fn test_shift_left_clamps_at_20() {
    let mut app = make_app();
    app.ui.left_pct = 21;
    let key = make_key_with_mod(KeyCode::Left, KeyModifiers::SHIFT);
    handle_key(&mut app, key).await;
    assert_eq!(app.ui.left_pct, 20);
}

#[tokio::test]
async fn test_shift_right_resizes_left_panel() {
    let mut app = make_app();
    app.ui.left_pct = 50;
    let key = make_key_with_mod(KeyCode::Right, KeyModifiers::SHIFT);
    handle_key(&mut app, key).await;
    assert_eq!(app.ui.left_pct, 51);
}

#[tokio::test]
async fn test_shift_right_clamps_at_80() {
    let mut app = make_app();
    app.ui.left_pct = 79;
    let key = make_key_with_mod(KeyCode::Right, KeyModifiers::SHIFT);
    handle_key(&mut app, key).await;
    assert_eq!(app.ui.left_pct, 80);
}

#[tokio::test]
async fn test_ctrl_f10_all_panels_visible() {
    let mut app = make_app();
    app.ui.panel_visibility = 0;
    app.log.log_expanded = true;
    let key = make_key_with_mod(KeyCode::F(10), KeyModifiers::CONTROL);
    handle_key(&mut app, key).await;
    assert_eq!(app.ui.panel_visibility, 0b111111);
    assert!(!app.log.log_expanded);
}

#[tokio::test]
async fn test_ctrl_l_cycles_language() {
    let mut app = make_app();
    // Reset global i18n state to ensure clean slate
    i18n::set_language("en");
    app.config.language = "en".to_string();
    // Verify app config starts at English
    assert_eq!(app.config.language, "en");
    let key = make_key_with_mod(KeyCode::Char('l'), KeyModifiers::CONTROL);
    handle_key(&mut app, key).await;
    // After cycling, language should be French
    assert_eq!(app.config.language, "fr");
    // Reset for other tests
    i18n::set_language("en");
}

#[tokio::test]
async fn test_ctrl_k_kills_server() {
    let mut app = make_app();
    app.server.server_handle = Some(ServerHandle {
        port: 8080,
        host: "127.0.0.1".into(),
        pid: 1234,
        kill_tx: tokio::sync::mpsc::channel(1).0,
    });
    let key = make_key_with_mod(
        KeyCode::Char('k'),
        KeyModifiers::CONTROL | KeyModifiers::ALT,
    );
    handle_key(&mut app, key).await;
    assert!(app.server.server_handle.is_none());
    // Kill is now sent via channel, server_handle is taken
}

#[tokio::test]
async fn test_ctrl_k_no_server_logs_warning() {
    let mut app = make_app();
    i18n::set_language("en");
    let key = make_key_with_mod(
        KeyCode::Char('k'),
        KeyModifiers::CONTROL | KeyModifiers::ALT,
    );
    handle_key(&mut app, key).await;
    let msg = &app.log.log_entries.back().unwrap().message;
    let valid = [
        "No server is running",
        "Aucun serveur en cours d'exécution",
        "Nessun server in esecuzione",
    ];
    assert!(
        valid.contains(&msg.as_str()) || msg.contains("No server is running"),
        "Unexpected warning log message: {}",
        msg
    );
}

#[tokio::test]
async fn test_ctrl_k_opens_cmdline() {
    let mut app = make_app();
    let key = make_key_with_mod(KeyCode::Char('k'), KeyModifiers::CONTROL);
    handle_key(&mut app, key).await;
    assert!(matches!(app.ui.global_mode, GlobalMode::CmdLine { .. }));
}

#[tokio::test]
async fn test_slash_opens_search_mode() {
    let mut app = make_app();
    app.ui.panel_visibility = 0b111111;
    let key = make_key(KeyCode::Char('/'));
    handle_key(&mut app, key).await;
    assert!(matches!(app.models_mode, ModelsMode::Search { .. }));
    assert_eq!(app.ui.active_panel, ActivePanel::Models);
}

#[tokio::test]
async fn test_slash_hides_panels() {
    let mut app = make_app();
    app.ui.panel_visibility = 0b111111;
    let key = make_key(KeyCode::Char('/'));
    handle_key(&mut app, key).await;
    // Panels 4 and 5 should be hidden
    assert!(!app.is_panel_visible(4));
    assert!(!app.is_panel_visible(5));
}

#[tokio::test]
async fn test_about_opens_about_mode() {
    let mut app = make_app();
    let key = make_key(KeyCode::Char('A'));
    handle_key(&mut app, key).await;
    assert!(matches!(app.ui.global_mode, GlobalMode::About));
}

// ── Confirmation dialog ─────────────────────────────────────────

#[tokio::test]
async fn test_confirmation_y_confirms_exit() {
    let mut app = make_app();
    app.model_states.insert(
        "model.gguf".into(),
        ModelState::Loaded {
            port: 8080,
            pid: 1234,
        },
    );
    app.ui.global_mode = GlobalMode::Confirmation {
        selected: true,
        kind: ConfirmationKind::Exit,
        detail: None,
        display_name: String::new(),
    };
    let key = make_key(KeyCode::Char('y'));
    handle_key(&mut app, key).await;
    assert!(!app.running);
    assert!(matches!(app.ui.global_mode, GlobalMode::Normal));
}

#[tokio::test]
async fn test_confirmation_y_confirms_delete() {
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
        selected: true,
        kind: ConfirmationKind::Delete,
        detail: None,
        display_name: String::new(),
    };
    let key = make_key(KeyCode::Char('y'));
    handle_key(&mut app, key).await;
    assert!(matches!(app.ui.global_mode, GlobalMode::Normal));
}

#[tokio::test]
async fn test_confirmation_n_cancels() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::Confirmation {
        selected: true,
        kind: ConfirmationKind::Exit,
        detail: None,
        display_name: String::new(),
    };
    let key = make_key(KeyCode::Char('n'));
    handle_key(&mut app, key).await;
    assert!(app.running);
    assert!(matches!(app.ui.global_mode, GlobalMode::Normal));
}

#[tokio::test]
async fn test_confirmation_esc_cancels() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::Confirmation {
        selected: true,
        kind: ConfirmationKind::Exit,
        detail: None,
        display_name: String::new(),
    };
    let key = make_key(KeyCode::Esc);
    handle_key(&mut app, key).await;
    assert!(app.running);
    assert!(matches!(app.ui.global_mode, GlobalMode::Normal));
}

#[tokio::test]
async fn test_confirmation_tab_toggles_selection() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::Confirmation {
        selected: false,
        kind: ConfirmationKind::Exit,
        detail: None,
        display_name: String::new(),
    };
    let key = make_key(KeyCode::Tab);
    handle_key(&mut app, key).await;
    if let GlobalMode::Confirmation { selected, .. } = app.ui.global_mode {
        assert!(selected);
    }
}

#[tokio::test]
async fn test_confirmation_left_toggles_selection() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::Confirmation {
        selected: true,
        kind: ConfirmationKind::Exit,
        detail: None,
        display_name: String::new(),
    };
    let key = make_key(KeyCode::Left);
    handle_key(&mut app, key).await;
    if let GlobalMode::Confirmation { selected, .. } = app.ui.global_mode {
        assert!(!selected);
    }
}

#[tokio::test]
async fn test_confirmation_right_toggles_selection() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::Confirmation {
        selected: false,
        kind: ConfirmationKind::Exit,
        detail: None,
        display_name: String::new(),
    };
    let key = make_key(KeyCode::Right);
    handle_key(&mut app, key).await;
    if let GlobalMode::Confirmation { selected, .. } = app.ui.global_mode {
        assert!(selected);
    }
}

#[tokio::test]
async fn test_confirmation_up_toggles_selection() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::Confirmation {
        selected: true,
        kind: ConfirmationKind::Exit,
        detail: None,
        display_name: String::new(),
    };
    let key = make_key(KeyCode::Up);
    handle_key(&mut app, key).await;
    if let GlobalMode::Confirmation { selected, .. } = app.ui.global_mode {
        assert!(!selected);
    }
}

#[tokio::test]
async fn test_confirmation_down_toggles_selection() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::Confirmation {
        selected: false,
        kind: ConfirmationKind::Exit,
        detail: None,
        display_name: String::new(),
    };
    let key = make_key(KeyCode::Down);
    handle_key(&mut app, key).await;
    if let GlobalMode::Confirmation { selected, .. } = app.ui.global_mode {
        assert!(selected);
    }
}

#[tokio::test]
async fn test_confirmation_enter_with_selected_confirms() {
    let mut app = make_app();
    app.model_states.insert(
        "model.gguf".into(),
        ModelState::Loaded {
            port: 8080,
            pid: 1234,
        },
    );
    app.ui.global_mode = GlobalMode::Confirmation {
        selected: true,
        kind: ConfirmationKind::Exit,
        detail: None,
        display_name: String::new(),
    };
    let key = make_key(KeyCode::Enter);
    handle_key(&mut app, key).await;
    assert!(!app.running);
    assert!(matches!(app.ui.global_mode, GlobalMode::Normal));
}

#[tokio::test]
async fn test_confirmation_enter_without_selected_cancels() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::Confirmation {
        selected: false,
        kind: ConfirmationKind::Exit,
        detail: None,
        display_name: String::new(),
    };
    let key = make_key(KeyCode::Enter);
    handle_key(&mut app, key).await;
    assert!(app.running);
    assert!(matches!(app.ui.global_mode, GlobalMode::Normal));
}

#[tokio::test]
async fn test_confirmation_ctrl_h_cancels() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::Confirmation {
        selected: true,
        kind: ConfirmationKind::Exit,
        detail: None,
        display_name: String::new(),
    };
    let key = make_key_with_mod(KeyCode::Char('h'), KeyModifiers::CONTROL);
    handle_key(&mut app, key).await;
    assert!(app.running);
    assert!(matches!(app.ui.global_mode, GlobalMode::Normal));
}

// ── CmdLine overlay ─────────────────────────────────────────────

#[tokio::test]
async fn test_cmdline_esc_closes() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::CmdLine {
        cmd_line: "llama-server -m model.gguf".into(),
    };
    let key = make_key(KeyCode::Esc);
    handle_key(&mut app, key).await;
    assert!(matches!(app.ui.global_mode, GlobalMode::Normal));
}

#[tokio::test]
async fn test_cmdline_e_exports_script() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::CmdLine {
        cmd_line: "llama-server -m model.gguf".into(),
    };
    let key = make_key(KeyCode::Char('e'));
    handle_key(&mut app, key).await;

    let is_windows = cfg!(target_os = "windows");
    let script_path = if is_windows {
        std::env::temp_dir().join("test_llamaserver.bat")
    } else {
        std::env::temp_dir().join("test_llamaserver.sh")
    };

    assert!(script_path.exists());
    // Clean up
    let _ = std::fs::remove_file(script_path);
}

// ── Search mode ─────────────────────────────────────────────────

#[tokio::test]
async fn test_esc_exits_search_returns_to_list() {
    let mut app = make_app();
    make_search_mode(&mut app);
    let key = make_key(KeyCode::Esc);
    handle_key(&mut app, key).await;
    assert!(matches!(app.models_mode, ModelsMode::List { .. }));
}

#[tokio::test]
async fn test_esc_restores_panel_visibility() {
    let mut app = make_app();
    make_search_mode(&mut app);
    let key = make_key(KeyCode::Esc);
    handle_key(&mut app, key).await;
    // Panels should be visible again
    assert!(app.is_panel_visible(4));
    assert!(app.is_panel_visible(5));
}

#[tokio::test]
async fn test_enter_in_empty_search_does_nothing() {
    let mut app = make_app();
    app.models_mode = ModelsMode::Search {
        query: String::new(),
        results: vec![],
        sort_by: SearchSort::Relevance,
        show_readme: true,
        page: 0,
        loading: false,
        has_more: true,
    };
    app.ui.active_panel = ActivePanel::Models;
    let key = make_key(KeyCode::Enter);
    handle_key(&mut app, key).await;
    // Should remain in search mode with empty query
    assert!(matches!(app.models_mode, ModelsMode::Search { query, .. } if query.is_empty()));
}

#[tokio::test]
async fn test_enter_in_search_with_selected_model() {
    let mut app = make_app();
    app.models_mode = ModelsMode::Search {
        query: "qwen".into(),
        results: vec![SearchResult {
            model_id: "qwen-model".into(),
            model_name: "Qwen".into(),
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
            created_at: Some("2024-01-01".into()),
            downloaded: false,
        }],
        sort_by: SearchSort::Relevance,
        show_readme: true,
        page: 0,
        loading: false,
        has_more: true,
    };
    app.ui.active_panel = ActivePanel::Models;
    app.search.search_results_idx = Some(0);
    let key = make_key(KeyCode::Enter);
    handle_key(&mut app, key).await;
    // Enter in search mode attempts to load files for selected model
    // Mode stays in Search since network calls fail in tests
    assert!(matches!(app.models_mode, ModelsMode::Search { .. }));
}

#[tokio::test]
async fn test_backspace_in_search_query_no_effect() {
    let mut app = make_app();
    app.models_mode = ModelsMode::Search {
        query: "test".into(),
        results: vec![],
        sort_by: SearchSort::Relevance,
        show_readme: true,
        page: 0,
        loading: false,
        has_more: true,
    };
    app.ui.active_panel = ActivePanel::Models;
    let key = make_key(KeyCode::Backspace);
    handle_key(&mut app, key).await;
    // Backspace is handled by SearchInput overlay, not in search mode
    if let ModelsMode::Search { query, .. } = &app.models_mode {
        assert_eq!(query, "test");
    }
}

#[tokio::test]
async fn test_char_in_search_query_no_effect() {
    let mut app = make_app();
    app.models_mode = ModelsMode::Search {
        query: String::new(),
        results: vec![],
        sort_by: SearchSort::Relevance,
        show_readme: true,
        page: 0,
        loading: false,
        has_more: true,
    };
    app.ui.active_panel = ActivePanel::Models;
    let key = make_key(KeyCode::Char('q'));
    handle_key(&mut app, key).await;
    // Char keys are handled by SearchInput overlay, not in search mode
    if let ModelsMode::Search { query, .. } = &app.models_mode {
        assert_eq!(query, "");
    }
}

#[tokio::test]
async fn test_search_down_moves_selection() {
    let mut app = make_app();
    app.models_mode = ModelsMode::Search {
        query: "test".into(),
        results: vec![
            SearchResult {
                model_id: "a".into(),
                model_name: "A".into(),
                tags: vec![],
                downloads: 0,
                likes: 0,
                pipeline_tag: None,
                size: None,
                parameters: None,
                capabilities: vec![],
                context_length: None,
                readme: None,
                quantization: None,
                license: None,
                trending_score: 0,
                created_at: None,
                downloaded: false,
            },
            SearchResult {
                model_id: "b".into(),
                model_name: "B".into(),
                tags: vec![],
                downloads: 0,
                likes: 0,
                pipeline_tag: None,
                size: None,
                parameters: None,
                capabilities: vec![],
                context_length: None,
                readme: None,
                quantization: None,
                license: None,
                trending_score: 0,
                created_at: None,
                downloaded: false,
            },
        ],
        sort_by: SearchSort::Relevance,
        show_readme: true,
        page: 0,
        loading: false,
        has_more: true,
    };
    app.ui.active_panel = ActivePanel::Models;
    app.search.search_results_idx = Some(0);
    let key = make_key(KeyCode::Down);
    handle_key(&mut app, key).await;
    assert_eq!(app.search.search_results_idx, Some(1));
}

#[tokio::test]
async fn test_search_down_at_end_stays() {
    let mut app = make_app();
    app.models_mode = ModelsMode::Search {
        query: "test".into(),
        results: vec![SearchResult {
            model_id: "a".into(),
            model_name: "A".into(),
            tags: vec![],
            downloads: 0,
            likes: 0,
            pipeline_tag: None,
            size: None,
            parameters: None,
            capabilities: vec![],
            context_length: None,
            readme: None,
            quantization: None,
            license: None,
            trending_score: 0,
            created_at: None,
            downloaded: false,
        }],
        sort_by: SearchSort::Relevance,
        show_readme: true,
        page: 0,
        loading: false,
        has_more: true,
    };
    app.ui.active_panel = ActivePanel::Models;
    app.search.search_results_idx = Some(0);
    let key = make_key(KeyCode::Down);
    handle_key(&mut app, key).await;
    assert_eq!(app.search.search_results_idx, Some(0));
}

#[tokio::test]
async fn test_search_down_from_none_selects_first() {
    let mut app = make_app();
    app.models_mode = ModelsMode::Search {
        query: "test".into(),
        results: vec![SearchResult {
            model_id: "a".into(),
            model_name: "A".into(),
            tags: vec![],
            downloads: 0,
            likes: 0,
            pipeline_tag: None,
            size: None,
            parameters: None,
            capabilities: vec![],
            context_length: None,
            readme: None,
            quantization: None,
            license: None,
            trending_score: 0,
            created_at: None,
            downloaded: false,
        }],
        sort_by: SearchSort::Relevance,
        show_readme: true,
        page: 0,
        loading: false,
        has_more: true,
    };
    app.ui.active_panel = ActivePanel::Models;
    app.search.search_results_idx = None;
    let key = make_key(KeyCode::Down);
    handle_key(&mut app, key).await;
    assert_eq!(app.search.search_results_idx, Some(0));
}

#[tokio::test]
async fn test_search_up_moves_selection() {
    let mut app = make_app();
    app.models_mode = ModelsMode::Search {
        query: "test".into(),
        results: vec![
            SearchResult {
                model_id: "a".into(),
                model_name: "A".into(),
                tags: vec![],
                downloads: 0,
                likes: 0,
                pipeline_tag: None,
                size: None,
                parameters: None,
                capabilities: vec![],
                context_length: None,
                readme: None,
                quantization: None,
                license: None,
                trending_score: 0,
                created_at: None,
                downloaded: false,
            },
            SearchResult {
                model_id: "b".into(),
                model_name: "B".into(),
                tags: vec![],
                downloads: 0,
                likes: 0,
                pipeline_tag: None,
                size: None,
                parameters: None,
                capabilities: vec![],
                context_length: None,
                readme: None,
                quantization: None,
                license: None,
                trending_score: 0,
                created_at: None,
                downloaded: false,
            },
        ],
        sort_by: SearchSort::Relevance,
        show_readme: true,
        page: 0,
        loading: false,
        has_more: true,
    };
    app.ui.active_panel = ActivePanel::Models;
    app.search.search_results_idx = Some(1);
    let key = make_key(KeyCode::Up);
    handle_key(&mut app, key).await;
    assert_eq!(app.search.search_results_idx, Some(0));
}

#[tokio::test]
async fn test_search_up_at_zero_stays() {
    let mut app = make_app();
    app.models_mode = ModelsMode::Search {
        query: "test".into(),
        results: vec![SearchResult {
            model_id: "a".into(),
            model_name: "A".into(),
            tags: vec![],
            downloads: 0,
            likes: 0,
            pipeline_tag: None,
            size: None,
            parameters: None,
            capabilities: vec![],
            context_length: None,
            readme: None,
            quantization: None,
            license: None,
            trending_score: 0,
            created_at: None,
            downloaded: false,
        }],
        sort_by: SearchSort::Relevance,
        show_readme: true,
        page: 0,
        loading: false,
        has_more: true,
    };
    app.ui.active_panel = ActivePanel::Models;
    app.search.search_results_idx = Some(0);
    let key = make_key(KeyCode::Up);
    handle_key(&mut app, key).await;
    assert_eq!(app.search.search_results_idx, Some(0));
}

#[tokio::test]
async fn test_search_sort_cycles() {
    let mut app = make_app();
    app.models_mode = ModelsMode::Search {
        query: "test".into(),
        results: vec![
            SearchResult {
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
                created_at: Some("2024-01-01".into()),
                downloaded: false,
            },
            SearchResult {
                model_id: "b".into(),
                model_name: "B".into(),
                tags: vec![],
                downloads: 200,
                likes: 20,
                pipeline_tag: None,
                size: None,
                parameters: None,
                capabilities: vec![],
                context_length: None,
                readme: None,
                quantization: None,
                license: None,
                trending_score: 60,
                created_at: Some("2024-02-01".into()),
                downloaded: false,
            },
        ],
        sort_by: SearchSort::Relevance,
        show_readme: true,
        page: 0,
        loading: false,
        has_more: true,
    };
    app.ui.active_panel = ActivePanel::Models;
    let key = make_key_with_mod(KeyCode::Char('S'), KeyModifiers::SHIFT);
    handle_key(&mut app, key).await;
    if let ModelsMode::Search {
        sort_by, results, ..
    } = &app.models_mode
    {
        assert_eq!(*sort_by, SearchSort::Downloads);
        // Results should be sorted by downloads descending
        assert_eq!(results[0].model_id, "b");
        assert_eq!(results[1].model_id, "a");
    }
}

// ── Files mode ──────────────────────────────────────────────────

#[tokio::test]
async fn test_files_esc_returns_to_search() {
    let mut app = make_app();
    make_files_mode(&mut app);
    let key = make_key(KeyCode::Esc);
    handle_key(&mut app, key).await;
    assert!(matches!(app.models_mode, ModelsMode::Search { .. }));
}

#[tokio::test]
async fn test_files_down_moves_selection() {
    let mut app = make_app();
    make_files_mode(&mut app);
    let key = make_key(KeyCode::Down);
    handle_key(&mut app, key).await;
    if let ModelsMode::Files { selected_idx, .. } = &app.models_mode {
        assert_eq!(*selected_idx, Some(1));
    }
}

#[tokio::test]
async fn test_files_up_moves_selection() {
    let mut app = make_app();
    make_files_mode(&mut app);
    if let ModelsMode::Files { selected_idx, .. } = &mut app.models_mode {
        *selected_idx = Some(1);
    }
    let key = make_key(KeyCode::Up);
    handle_key(&mut app, key).await;
    if let ModelsMode::Files { selected_idx, .. } = &app.models_mode {
        assert_eq!(*selected_idx, Some(0));
    }
}

#[tokio::test]
async fn test_files_enter_sets_pending_download() {
    let mut app = make_app();
    make_files_mode(&mut app);
    app.config.models_dirs = vec![std::path::PathBuf::from("/tmp")];
    let key = make_key(KeyCode::Enter);
    handle_key(&mut app, key).await;
    let event = app.pending_rx.try_recv();
    assert!(event.is_ok());
    if let Ok(llm_manager::tui::app::pending_events::PendingEvent::Download {
        model_id,
        filename,
        url,
        file_size,
        subdir,
    }) = event
    {
        assert_eq!(model_id, "test/model");
        assert_eq!(filename, "model-q4.gguf");
        assert_eq!(url, "https://example.com/q4");
        assert_eq!(file_size, 4_000_000_000);
        assert_eq!(subdir, "test/model");
    } else {
        panic!("Expected PendingEvent::Download");
    }
}

#[tokio::test]
async fn test_files_enter_duplicate_download_warns() {
    let mut app = make_app();
    make_files_mode(&mut app);
    app.config.models_dirs = vec![std::path::PathBuf::from("/tmp")];
    // Trigger first download
    let key1 = make_key(KeyCode::Enter);
    handle_key(&mut app, key1).await;
    // pending_download should be set
}

#[tokio::test]
async fn test_files_enter_with_readme_focused_sets_pending_download() {
    let mut app = make_app();
    make_files_mode(&mut app);
    app.ui.active_panel = ActivePanel::SearchReadme;
    app.config.models_dirs = vec![std::path::PathBuf::from("/tmp")];
    let key = make_key(KeyCode::Enter);
    handle_key(&mut app, key).await;
    let event = app.pending_rx.try_recv();
    assert!(event.is_ok());
    if let Ok(llm_manager::tui::app::pending_events::PendingEvent::Download {
        model_id,
        filename,
        url,
        file_size,
        subdir,
    }) = event
    {
        assert_eq!(model_id, "test/model");
        assert_eq!(filename, "model-q4.gguf");
        assert_eq!(url, "https://example.com/q4");
        assert_eq!(file_size, 4_000_000_000);
        assert_eq!(subdir, "test/model");
    } else {
        panic!("Expected PendingEvent::Download");
    }
}

#[tokio::test]
async fn test_readme_left_returns_to_models_panel() {
    let mut app = make_app();
    app.models_mode = ModelsMode::Search {
        query: "test".into(),
        results: vec![],
        sort_by: SearchSort::Relevance,
        show_readme: true,
        page: 0,
        loading: false,
        has_more: false,
    };
    app.ui.active_panel = ActivePanel::SearchReadme;

    let key = make_key(KeyCode::Left);
    handle_key(&mut app, key).await;

    assert_eq!(app.ui.active_panel, ActivePanel::Models);
}

#[tokio::test]
async fn test_global_alt_c_cancels_download() {
    let mut app = make_app();
    app.download
        .download_progress
        .push(llm_manager::models::DownloadState::new(
            "test/model".into(),
            "model-q4.gguf".into(),
            4_000_000_000,
        ));
    app.download.downloading = true;
    app.download.download_scroll_state.select(Some(0));

    let key = make_key_with_mod(KeyCode::Char('c'), KeyModifiers::ALT);
    handle_key(&mut app, key).await;

    assert!(!app.download.downloading);
    assert!(app.download.download_progress.is_empty());
}

// ── Settings panel ──────────────────────────────────────────────

#[tokio::test]
async fn test_settings_down_increases_selected_idx() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::LlmSettings;
    app.settings_state.settings_selected_idx = 0;
    let key = make_key(KeyCode::Down);
    handle_key(&mut app, key).await;
    assert_eq!(app.settings_state.settings_selected_idx, 1);
}

#[tokio::test]
async fn test_settings_up_decreases_selected_idx() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::LlmSettings;
    app.settings_state.settings_selected_idx = 5;
    let key = make_key(KeyCode::Up);
    handle_key(&mut app, key).await;
    assert_eq!(app.settings_state.settings_selected_idx, 4);
}

#[tokio::test]
async fn test_settings_up_at_zero_stays() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::LlmSettings;
    app.settings_state.settings_selected_idx = 0;
    let key = make_key(KeyCode::Up);
    handle_key(&mut app, key).await;
    assert_eq!(app.settings_state.settings_selected_idx, 0);
}

#[tokio::test]
async fn test_settings_arrow_right_increases_context() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::LlmSettings;
    app.settings_state.settings_selected_idx = 1; // Context length field (index 1)
    let initial = app.settings.context_length;
    let key = make_key(KeyCode::Right);
    handle_key(&mut app, key).await;
    assert!(app.settings.context_length > initial);
}

#[tokio::test]
async fn test_settings_arrow_left_decreases_context() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::LlmSettings;
    app.settings_state.settings_selected_idx = 1; // Context length field (index 1)
    let initial = app.settings.context_length;
    let key = make_key(KeyCode::Left);
    handle_key(&mut app, key).await;
    assert!(app.settings.context_length < initial);
}

#[tokio::test]
async fn test_settings_enter_opens_edit_buffer_for_context() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::LlmSettings;
    app.settings_state.settings_selected_idx = 0; // System prompt preset field (index 0)
    let key = make_key(KeyCode::Enter);
    handle_key(&mut app, key).await;
    // Enter on system prompt preset opens the prompt picker, not edit buffer
    assert!(matches!(
        app.ui.global_mode,
        GlobalMode::PromptPicker { .. }
    ));
}

// ── Log panel ───────────────────────────────────────────────────

#[tokio::test]
async fn test_log_down_increases_scroll() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Log;
    let key = make_key(KeyCode::Down);
    handle_key(&mut app, key).await;
    assert_eq!(app.log.log_scroll_offset, 1);
}

#[tokio::test]
async fn test_log_up_decreases_scroll() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Log;
    app.log.log_scroll_offset = 10;
    let key = make_key(KeyCode::Up);
    handle_key(&mut app, key).await;
    assert_eq!(app.log.log_scroll_offset, 9);
}

#[tokio::test]
async fn test_log_up_disarms_follow() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Log;
    app.log.log_follow = true;
    let key = make_key(KeyCode::Up);
    handle_key(&mut app, key).await;
    assert!(!app.log.log_follow);
}

#[tokio::test]
async fn test_log_down_at_bottom_keeps_follow() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Log;
    app.log.log_total_lines = 100;
    app.log.log_inner_height = 20;
    app.log.log_scroll_offset = 80; // at bottom
    app.log.log_follow = true;
    let key = make_key(KeyCode::Down);
    handle_key(&mut app, key).await;
    assert_eq!(app.log.log_scroll_offset, 81);
    // Handler must not disarm follow; render clamps and keeps following
    assert!(app.log.log_follow);
}

#[tokio::test]
async fn test_log_down_in_manual_mode_does_not_force_follow() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Log;
    app.log.log_total_lines = 100;
    app.log.log_inner_height = 20;
    app.log.log_scroll_offset = 94;
    app.log.log_follow = false;
    let key = make_key(KeyCode::Down);
    handle_key(&mut app, key).await;
    // Follow re-arm is decided by render when user reaches the bottom
    assert!(!app.log.log_follow);
}

#[tokio::test]
async fn test_log_page_down_at_bottom_keeps_follow() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Log;
    app.log.log_total_lines = 100;
    app.log.log_inner_height = 20;
    app.log.log_scroll_offset = 80; // at bottom
    app.log.log_follow = true;
    let key = make_key(KeyCode::PageDown);
    handle_key(&mut app, key).await;
    assert_eq!(app.log.log_scroll_offset, 95);
    assert!(app.log.log_follow);
}

#[tokio::test]
async fn test_log_page_up_disarms_follow() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Log;
    app.log.log_follow = true;
    let key = make_key(KeyCode::PageUp);
    handle_key(&mut app, key).await;
    assert!(!app.log.log_follow);
}

#[tokio::test]
async fn test_log_g_jumps_top_and_disarms_follow() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Log;
    app.log.log_scroll_offset = 50;
    app.log.log_follow = true;
    let key = make_key(KeyCode::Char('g'));
    handle_key(&mut app, key).await;
    assert_eq!(app.log.log_scroll_offset, 0);
    assert!(!app.log.log_follow);
}

#[tokio::test]
async fn test_log_capital_g_enables_follow() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Log;
    app.log.log_follow = false;
    let key = make_key(KeyCode::Char('G'));
    handle_key(&mut app, key).await;
    assert!(app.log.log_follow);
}

#[tokio::test]
async fn test_log_f_toggles_follow() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Log;
    app.log.log_follow = true;
    let key = make_key(KeyCode::Char('f'));
    handle_key(&mut app, key).await;
    assert!(!app.log.log_follow);
    let key = make_key(KeyCode::Char('f'));
    handle_key(&mut app, key).await;
    assert!(app.log.log_follow);
}

#[tokio::test]
async fn test_esc_collapses_log() {
    let mut app = make_app();
    app.log.log_expanded = true;
    app.search.filtering_local = false;
    let key = make_key(KeyCode::Esc);
    handle_key(&mut app, key).await;
    assert!(!app.log.log_expanded);
}

#[tokio::test]
async fn test_esc_does_not_collapse_when_filtering() {
    let mut app = make_app();
    app.log.log_expanded = true;
    app.search.filtering_local = true;
    let key = make_key(KeyCode::Esc);
    handle_key(&mut app, key).await;
    assert!(app.log.log_expanded);
}

// ── Downloads panel ─────────────────────────────────────────────

#[tokio::test]
async fn test_downloads_panel_down_increases_selection() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Downloads;
    let key = make_key(KeyCode::Down);
    handle_key(&mut app, key).await;
}

#[tokio::test]
async fn test_downloads_panel_up_decreases_selection() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Downloads;
    app.download.download_scroll_state.select(Some(5));
    let key = make_key(KeyCode::Up);
    handle_key(&mut app, key).await;
}

// ── Host picker ─────────────────────────────────────────────────

#[tokio::test]
async fn test_host_picker_up_decreases_selection() {
    let mut app = make_app();
    app.picker.host_picker_entries = vec![
        ("127.0.0.1".into(), "lo".into()),
        ("192.168.1.1".into(), "eth0".into()),
    ];
    app.ui.global_mode = GlobalMode::HostPicker {
        entries: app.picker.host_picker_entries.clone(),
        selected: 1,
    };
    let key = make_key(KeyCode::Up);
    handle_key(&mut app, key).await;
    if let GlobalMode::HostPicker { selected, .. } = app.ui.global_mode {
        assert_eq!(selected, 0);
    }
}

#[tokio::test]
async fn test_host_picker_down_increases_selection() {
    let mut app = make_app();
    app.picker.host_picker_entries = vec![
        ("127.0.0.1".into(), "lo".into()),
        ("192.168.1.1".into(), "eth0".into()),
    ];
    app.ui.global_mode = GlobalMode::HostPicker {
        entries: app.picker.host_picker_entries.clone(),
        selected: 0,
    };
    let key = make_key(KeyCode::Down);
    handle_key(&mut app, key).await;
    if let GlobalMode::HostPicker { selected, .. } = app.ui.global_mode {
        assert_eq!(selected, 1);
    }
}

#[tokio::test]
async fn test_host_picker_down_clamps_at_max() {
    let mut app = make_app();
    app.picker.host_picker_entries = vec![("127.0.0.1".into(), "lo".into())];
    app.ui.global_mode = GlobalMode::HostPicker {
        entries: app.picker.host_picker_entries.clone(),
        selected: 0,
    };
    let key = make_key(KeyCode::Down);
    handle_key(&mut app, key).await;
    if let GlobalMode::HostPicker { selected, .. } = app.ui.global_mode {
        assert_eq!(selected, 0);
    }
}

#[tokio::test]
async fn test_host_picker_enter_selects_host() {
    let mut app = make_app();
    app.picker.host_picker_entries = vec![("192.168.1.100".into(), "eth0".into())];
    app.ui.global_mode = GlobalMode::HostPicker {
        entries: app.picker.host_picker_entries.clone(),
        selected: 0,
    };
    let key = make_key(KeyCode::Enter);
    handle_key(&mut app, key).await;
    assert_eq!(app.settings.host, "192.168.1.100");
    assert!(matches!(app.ui.global_mode, GlobalMode::Normal));
}

#[tokio::test]
async fn test_host_picker_esc_exits() {
    let mut app = make_app();
    app.picker.host_picker_entries = vec![("127.0.0.1".into(), "lo".into())];
    app.ui.global_mode = GlobalMode::HostPicker {
        entries: app.picker.host_picker_entries.clone(),
        selected: 0,
    };
    let key = make_key(KeyCode::Esc);
    handle_key(&mut app, key).await;
    assert!(matches!(app.ui.global_mode, GlobalMode::Normal));
}

// ── Backend picker ──────────────────────────────────────────────

#[tokio::test]
async fn test_backend_picker_up_decreases_selection() {
    let mut app = make_app();
    app.picker.backend_picker_entries = vec![(Backend::Cpu, Some("b4100".into()))];
    app.ui.global_mode = GlobalMode::BackendPicker {
        entries: app.picker.backend_picker_entries.clone(),
        selected: 1,
    };
    let key = make_key(KeyCode::Up);
    handle_key(&mut app, key).await;
    if let GlobalMode::BackendPicker { selected, .. } = app.ui.global_mode {
        assert_eq!(selected, 0);
    }
}

#[tokio::test]
async fn test_backend_picker_down_increases_selection() {
    let mut app = make_app();
    app.picker.backend_picker_entries = vec![(Backend::Cpu, Some("b4100".into()))];
    app.ui.global_mode = GlobalMode::BackendPicker {
        entries: app.picker.backend_picker_entries.clone(),
        selected: 0,
    };
    let key = make_key(KeyCode::Down);
    handle_key(&mut app, key).await;
    if let GlobalMode::BackendPicker { selected, .. } = app.ui.global_mode {
        assert_eq!(selected, 0);
    }
}

#[tokio::test]
async fn test_backend_picker_enter_selects_backend() {
    let mut app = make_app();
    app.picker.backend_picker_entries = vec![(Backend::Cpu, Some("b4100".into()))];
    app.ui.global_mode = GlobalMode::BackendPicker {
        entries: app.picker.backend_picker_entries.clone(),
        selected: 0,
    };
    let key = make_key(KeyCode::Enter);
    handle_key(&mut app, key).await;
    assert_eq!(app.settings.backend, Backend::Cpu);
    assert!(matches!(app.ui.global_mode, GlobalMode::Normal));
}

#[tokio::test]
async fn test_backend_picker_esc_exits() {
    let mut app = make_app();
    app.picker.backend_picker_entries = vec![(Backend::Cpu, Some("b4100".into()))];
    app.ui.global_mode = GlobalMode::BackendPicker {
        entries: app.picker.backend_picker_entries.clone(),
        selected: 0,
    };
    let key = make_key(KeyCode::Esc);
    handle_key(&mut app, key).await;
    assert!(matches!(app.ui.global_mode, GlobalMode::Normal));
}

#[tokio::test]
async fn test_backend_picker_mouse_scroll() {
    let mut app = make_app();
    app.picker.backend_picker_entries = vec![
        (Backend::Cpu, Some("b1".into())),
        (Backend::Vulkan, Some("b2".into())),
        (Backend::Cuda, Some("b3".into())),
    ];
    app.ui.global_mode = GlobalMode::BackendPicker {
        entries: app.picker.backend_picker_entries.clone(),
        selected: 1,
    };

    // Test scroll down (increases selected index)
    let scroll_down_event = crossterm::event::MouseEvent {
        kind: crossterm::event::MouseEventKind::ScrollDown,
        column: 0,
        row: 0,
        modifiers: crossterm::event::KeyModifiers::empty(),
    };
    llm_manager::tui::event::handle_mouse(
        &mut app,
        scroll_down_event,
        ratatui::layout::Rect::new(0, 0, 80, 24),
    );
    if let GlobalMode::BackendPicker { selected, .. } = app.ui.global_mode {
        assert_eq!(selected, 2);
    } else {
        panic!("GlobalMode is not BackendPicker");
    }

    // Test scroll up (decreases selected index)
    let scroll_up_event = crossterm::event::MouseEvent {
        kind: crossterm::event::MouseEventKind::ScrollUp,
        column: 0,
        row: 0,
        modifiers: crossterm::event::KeyModifiers::empty(),
    };
    llm_manager::tui::event::handle_mouse(
        &mut app,
        scroll_up_event,
        ratatui::layout::Rect::new(0, 0, 80, 24),
    );
    if let GlobalMode::BackendPicker { selected, .. } = app.ui.global_mode {
        assert_eq!(selected, 1);
    } else {
        panic!("GlobalMode is not BackendPicker");
    }
}

// ── MaxConcurrentPicker ─────────────────────────────────────────

#[tokio::test]
async fn test_max_concurrent_picker_enter_valid() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::MaxConcurrentPicker { value: "5".into() };
    let key = make_key(KeyCode::Enter);
    handle_key(&mut app, key).await;
    assert_eq!(app.settings.max_concurrent_predictions, Some(5));
    assert!(matches!(app.ui.global_mode, GlobalMode::Normal));
}

#[tokio::test]
async fn test_max_concurrent_picker_enter_clamped_min() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::MaxConcurrentPicker { value: "0".into() };
    let key = make_key(KeyCode::Enter);
    handle_key(&mut app, key).await;
    assert_eq!(app.settings.max_concurrent_predictions, Some(1));
}

#[tokio::test]
async fn test_max_concurrent_picker_enter_clamped_max() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::MaxConcurrentPicker { value: "99".into() };
    let key = make_key(KeyCode::Enter);
    handle_key(&mut app, key).await;
    assert_eq!(app.settings.max_concurrent_predictions, Some(10));
}

#[tokio::test]
async fn test_max_concurrent_picker_char_adds_digit() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::MaxConcurrentPicker { value: "1".into() };
    let key = make_key(KeyCode::Char('5'));
    handle_key(&mut app, key).await;
    if let GlobalMode::MaxConcurrentPicker { value, .. } = &app.ui.global_mode {
        assert_eq!(value, "15");
    }
}

#[tokio::test]
async fn test_max_concurrent_picker_char_limits_length() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::MaxConcurrentPicker {
        value: "123".into(),
    };
    let key = make_key(KeyCode::Char('5'));
    handle_key(&mut app, key).await;
    if let GlobalMode::MaxConcurrentPicker { value, .. } = &app.ui.global_mode {
        assert_eq!(value, "123");
    }
}

#[tokio::test]
async fn test_max_concurrent_picker_backspace_removes() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::MaxConcurrentPicker { value: "12".into() };
    let key = make_key(KeyCode::Backspace);
    handle_key(&mut app, key).await;
    if let GlobalMode::MaxConcurrentPicker { value, .. } = &app.ui.global_mode {
        assert_eq!(value, "1");
    }
}

#[tokio::test]
async fn test_max_concurrent_picker_esc_exits() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::MaxConcurrentPicker { value: "5".into() };
    let key = make_key(KeyCode::Esc);
    handle_key(&mut app, key).await;
    assert!(matches!(app.ui.global_mode, GlobalMode::Normal));
}

// ── BenchTune mode ──────────────────────────────────────────────

#[tokio::test]
async fn test_bench_tune_esc_stops_server() {
    let mut app = make_app();
    app.server.server_handle = Some(ServerHandle {
        port: 8080,
        host: "127.0.0.1".into(),
        pid: 1234,
        kill_tx: tokio::sync::mpsc::channel(1).0,
    });
    app.bench_tune.bench_tune_running = true;
    app.models_mode = ModelsMode::BenchTune;
    let key = make_key(KeyCode::Esc);
    handle_key(&mut app, key).await;
    assert!(app.server.server_handle.is_none());
    // bench_tune_running stays true — task is still finishing up
    assert!(app.bench_tune.bench_tune_running);
    assert!(matches!(app.models_mode, ModelsMode::List { .. }));
}

#[tokio::test]
async fn test_bench_tune_down_moves_result_row() {
    let mut app = make_app();
    app.models_mode = ModelsMode::BenchTune;
    app.bench_tune.bench_tune_results = vec![
        BenchTuneResult {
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
        },
        BenchTuneResult {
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
        },
    ];
    app.bench_tune.bench_tune_result_row = 0;
    let key = make_key(KeyCode::Down);
    handle_key(&mut app, key).await;
    assert_eq!(app.bench_tune.bench_tune_result_row, 1);
}

#[tokio::test]
async fn test_bench_tune_up_decreases_result_row() {
    let mut app = make_app();
    app.models_mode = ModelsMode::BenchTune;
    app.bench_tune.bench_tune_results = vec![
        BenchTuneResult {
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
        },
        BenchTuneResult {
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
        },
    ];
    app.bench_tune.bench_tune_result_row = 1;
    let key = make_key(KeyCode::Up);
    handle_key(&mut app, key).await;
    assert_eq!(app.bench_tune.bench_tune_result_row, 0);
}

#[tokio::test]
async fn test_bench_tune_enter_opens_output_view() {
    let mut app = make_app();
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
        outputs: vec!["output1".into()],
        per_iteration_metrics: vec![],
        base_settings: None,
        server_command: None,
    }];
    app.bench_tune.bench_tune_result_row = 0;
    let key = make_key(KeyCode::Enter);
    handle_key(&mut app, key).await;
    assert_eq!(app.bench_tune.bench_tune_output_view, Some(0));
}

// ── BenchTune output view ───────────────────────────────────────

#[tokio::test]
async fn test_bench_tune_output_esc_closes() {
    let mut app = make_app();
    app.bench_tune.bench_tune_output_view = Some(0);
    let key = make_key(KeyCode::Esc);
    handle_key(&mut app, key).await;
    assert!(app.bench_tune.bench_tune_output_view.is_none());
}

#[tokio::test]
async fn test_bench_tune_output_down_increases_scroll() {
    let mut app = make_app();
    app.bench_tune.bench_tune_output_view = Some(0);
    let key = make_key(KeyCode::Down);
    handle_key(&mut app, key).await;
    assert_eq!(app.bench_tune.bench_tune_output_scroll, 1);
}

#[tokio::test]
async fn test_bench_tune_output_up_decreases_scroll() {
    let mut app = make_app();
    app.bench_tune.bench_tune_output_view = Some(0);
    app.bench_tune.bench_tune_output_scroll = 10;
    let key = make_key(KeyCode::Up);
    handle_key(&mut app, key).await;
    assert_eq!(app.bench_tune.bench_tune_output_scroll, 9);
}

#[tokio::test]
async fn test_bench_tune_output_page_down_increases_scroll_by_10() {
    let mut app = make_app();
    app.bench_tune.bench_tune_output_view = Some(0);
    let key = make_key(KeyCode::PageDown);
    handle_key(&mut app, key).await;
    assert_eq!(app.bench_tune.bench_tune_output_scroll, 10);
}

#[tokio::test]
async fn test_bench_tune_output_page_up_decreases_scroll_by_10() {
    let mut app = make_app();
    app.bench_tune.bench_tune_output_view = Some(0);
    app.bench_tune.bench_tune_output_scroll = 25;
    let key = make_key(KeyCode::PageUp);
    handle_key(&mut app, key).await;
    assert_eq!(app.bench_tune.bench_tune_output_scroll, 15);
}

// ── Panel help ──────────────────────────────────────────────────

#[tokio::test]
async fn test_panel_help_esc_closes() {
    let mut app = make_app();
    app.ui.panel_help = true;
    app.search.filtering_local = false;
    let key = make_key(KeyCode::Esc);
    handle_key(&mut app, key).await;
    assert!(!app.ui.panel_help);
}

#[tokio::test]
async fn test_panel_help_down_increases_offset() {
    let mut app = make_app();
    app.ui.panel_help = true;
    app.search.filtering_local = false;
    app.ui.panel_help_offset = 5;
    let key = make_key(KeyCode::Down);
    handle_key(&mut app, key).await;
    assert_eq!(app.ui.panel_help_offset, 6);
}

#[tokio::test]
async fn test_panel_help_up_decreases_offset() {
    let mut app = make_app();
    app.ui.panel_help = true;
    app.search.filtering_local = false;
    app.ui.panel_help_offset = 5;
    let key = make_key(KeyCode::Up);
    handle_key(&mut app, key).await;
    assert_eq!(app.ui.panel_help_offset, 4);
}

// ── Save settings ───────────────────────────────────────────────

#[tokio::test]
async fn test_ctrl_s_saves_settings() {
    let mut app = make_app();
    // Select a model so save_model_settings has something to save
    app.models = vec![DiscoveredModel {
        path: "/model.gguf".into(),
        name: "test".into(),
        file_size: 1000,
        display_name: "test".into(),
        pipeline_tag: None,
        capabilities: vec![],
    }];
    app.selected_model_idx = Some(0);
    app.model_settings_cache = app.settings.clone();
    app.settings.context_length = 4096;
    let key = make_key_with_mod(KeyCode::Char('s'), KeyModifiers::CONTROL);
    handle_key(&mut app, key).await;
}

#[tokio::test]
async fn test_ctrl_s_does_not_change_list_sort() {
    let mut app = make_app();
    app.models_mode = ModelsMode::List {
        sort_by: ListSort::Name,
    };
    app.ui.active_panel = ActivePanel::Models;
    let key = make_key_with_mod(KeyCode::Char('s'), KeyModifiers::CONTROL);
    handle_key(&mut app, key).await;
    if let ModelsMode::List { sort_by } = &app.models_mode {
        assert_eq!(*sort_by, ListSort::Name);
    } else {
        panic!("expected List mode");
    }
}

#[tokio::test]
async fn test_shift_s_cycles_list_sort() {
    let mut app = make_app();
    app.models_mode = ModelsMode::List {
        sort_by: ListSort::Name,
    };
    app.ui.active_panel = ActivePanel::Models;
    let key = make_key_with_mod(KeyCode::Char('S'), KeyModifiers::SHIFT);
    handle_key(&mut app, key).await;
    if let ModelsMode::List { sort_by } = &app.models_mode {
        assert_eq!(*sort_by, ListSort::Status);
    } else {
        panic!("expected List mode");
    }
}

// ── Log expanded in normal mode ─────────────────────────────────

#[tokio::test]
async fn test_esc_in_normal_mode_collapse_log() {
    let mut app = make_app();
    app.log.log_expanded = true;
    app.search.filtering_local = false;
    let key = make_key(KeyCode::Esc);
    handle_key(&mut app, key).await;
    assert!(!app.log.log_expanded);
}

// ── About overlay ───────────────────────────────────────────────

#[tokio::test]
async fn test_about_esc_exits() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::About;
    let key = make_key(KeyCode::Esc);
    handle_key(&mut app, key).await;
    assert!(matches!(app.ui.global_mode, GlobalMode::Normal));
}

// ── Profile picker ──────────────────────────────────────────────

#[tokio::test]
async fn test_profile_picker_up_decreases_selection() {
    let mut app = make_app();
    app.picker.profile_picker_entries = vec![("Qwen".into(), "Qwen profile".into())];
    app.ui.global_mode = GlobalMode::ProfilePicker {
        entries: app.picker.profile_picker_entries.clone(),
        selected: 1,
        profiles: vec![],
    };
    let key = make_key(KeyCode::Up);
    handle_key(&mut app, key).await;
    if let GlobalMode::ProfilePicker { selected, .. } = app.ui.global_mode {
        assert_eq!(selected, 0);
    }
}

#[tokio::test]
async fn test_profile_picker_enter_applies_profile() {
    let mut app = make_app();
    app.picker.profile_picker_entries = vec![("Qwen".into(), "Qwen profile".into())];
    app.ui.global_mode = GlobalMode::ProfilePicker {
        entries: app.picker.profile_picker_entries.clone(),
        selected: 0,
        profiles: vec![],
    };
    let key = make_key(KeyCode::Enter);
    handle_key(&mut app, key).await;
    assert!(matches!(app.ui.global_mode, GlobalMode::Normal));
}

#[tokio::test]
async fn test_profile_picker_esc_exits() {
    let mut app = make_app();
    app.picker.profile_picker_entries = vec![("Qwen".into(), "Qwen profile".into())];
    app.ui.global_mode = GlobalMode::ProfilePicker {
        entries: app.picker.profile_picker_entries.clone(),
        selected: 0,
        profiles: vec![],
    };
    let key = make_key(KeyCode::Esc);
    handle_key(&mut app, key).await;
    assert!(matches!(app.ui.global_mode, GlobalMode::Normal));
}

// ── Server settings panel ───────────────────────────────────────

#[tokio::test]
async fn test_server_settings_down_increases_selection() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::ServerSettings;
    app.settings_state.server_settings_selected_idx = 0;
    let key = make_key(KeyCode::Down);
    handle_key(&mut app, key).await;
    assert_eq!(app.settings_state.server_settings_selected_idx, 1);
}

#[tokio::test]
async fn test_server_settings_up_decreases_selection() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::ServerSettings;
    app.settings_state.server_settings_selected_idx = 3;
    let key = make_key(KeyCode::Up);
    handle_key(&mut app, key).await;
    assert_eq!(app.settings_state.server_settings_selected_idx, 2);
}

#[tokio::test]
async fn test_server_settings_enter_opens_host_picker() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::ServerSettings;
    app.settings_state.server_settings_selected_idx = 0;
    let key = make_key(KeyCode::Enter);
    handle_key(&mut app, key).await;
    assert!(matches!(app.ui.global_mode, GlobalMode::HostPicker { .. }));
}

#[tokio::test]
async fn test_server_settings_enter_opens_backend_picker() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::ServerSettings;
    app.settings_state.server_settings_selected_idx = 1;
    let key = make_key(KeyCode::Enter);
    handle_key(&mut app, key).await;
    assert!(matches!(
        app.ui.global_mode,
        GlobalMode::BackendPicker { .. }
    ));
}

// ── RpcManager overlay ──────────────────────────────────────────

#[tokio::test]
async fn test_rpc_manager_esc_exits() {
    let mut app = make_app();
    app.ui.global_mode = GlobalMode::RpcManager;
    let key = make_key(KeyCode::Esc);
    handle_key(&mut app, key).await;
}

// ── Tags modal ──────────────────────────────────────────────────

#[tokio::test]
async fn test_tags_modal_opens_from_settings() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::LlmSettings;
    app.edit.tags_editing = false;
    let key = make_key(KeyCode::Char('t'));
    handle_key(&mut app, key).await;
    assert!(app.edit.tags_editing);
    assert!(app.edit.tags_insert_mode);
    assert!(app.edit.tags_edit_buffer.is_empty());
}

#[tokio::test]
async fn test_tags_modal_esc_closes() {
    let mut app = make_app();
    app.edit.tags_editing = true;
    let key = make_key(KeyCode::Esc);
    handle_key(&mut app, key).await;
    assert!(!app.edit.tags_editing);
}

// ── Model load, load-on-error, load-after-error ──────────────────

#[tokio::test]
async fn test_models_enter_loads_available_model() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Models;
    app.models = vec![DiscoveredModel {
        path: "/tmp/test.gguf".into(),
        name: "test.gguf".into(),
        file_size: 1000,
        display_name: "test.gguf".into(),
        pipeline_tag: None,
        capabilities: vec![],
    }];
    app.selected_model_idx = Some(0);
    app.model_states
        .insert("test.gguf".into(), ModelState::Available);

    let key = make_key(KeyCode::Enter);
    handle_key(&mut app, key).await;

    // Normal mode: sends PendingEvent::Spawn
    let event = app.pending_rx.try_recv();
    assert!(event.is_ok());
    assert!(matches!(
        event.unwrap(),
        llm_manager::tui::app::pending_events::PendingEvent::Spawn { .. }
    ));
}

#[tokio::test]
async fn test_models_enter_reloads_failed_model() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Models;
    app.models = vec![DiscoveredModel {
        path: "/tmp/test.gguf".into(),
        name: "test.gguf".into(),
        file_size: 1000,
        display_name: "test.gguf".into(),
        pipeline_tag: None,
        capabilities: vec![],
    }];
    app.selected_model_idx = Some(0);
    app.model_states.insert(
        "test.gguf".into(),
        ModelState::Failed {
            error: "out of memory".into(),
        },
    );

    let key = make_key(KeyCode::Enter);
    handle_key(&mut app, key).await;

    // Normal mode: reloads by sending PendingEvent::Spawn
    let event = app.pending_rx.try_recv();
    assert!(event.is_ok());
    assert!(matches!(
        event.unwrap(),
        llm_manager::tui::app::pending_events::PendingEvent::Spawn { .. }
    ));
}

#[tokio::test]
async fn test_models_enter_on_already_loading_model_ignored() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Models;
    app.models = vec![DiscoveredModel {
        path: "/tmp/test.gguf".into(),
        name: "test.gguf".into(),
        file_size: 1000,
        display_name: "test.gguf".into(),
        pipeline_tag: None,
        capabilities: vec![],
    }];
    app.selected_model_idx = Some(0);
    app.model_states
        .insert("test.gguf".into(), ModelState::Loading);

    let key = make_key(KeyCode::Enter);
    handle_key(&mut app, key).await;

    // Must NOT send another spawn event
    let event = app.pending_rx.try_recv();
    assert!(event.is_err());
}

#[tokio::test]
async fn test_models_u_clears_failed_model() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::Models;
    app.models = vec![DiscoveredModel {
        path: "/tmp/test.gguf".into(),
        name: "test.gguf".into(),
        file_size: 1000,
        display_name: "test.gguf".into(),
        pipeline_tag: None,
        capabilities: vec![],
    }];
    app.selected_model_idx = Some(0);
    app.model_states.insert(
        "test.gguf".into(),
        ModelState::Failed {
            error: "bad model".into(),
        },
    );

    let key = make_key(KeyCode::Char('u'));
    handle_key(&mut app, key).await;

    // Pressing 'u' on a failed model clears it back to Available
    assert!(matches!(
        app.model_states.get("test.gguf"),
        Some(ModelState::Available)
    ));
    assert!(app.pending.active_model_hint_dirty);
}

// ── MMProj (multimodal projector) picker ────────────────────────

/// Index of the `mmproj` field in the expert-mode field list.
fn mmproj_idx(app: &App) -> usize {
    llm_manager::tui::settings::filtered_fields(true, &app.settings)
        .iter()
        .position(|f| f.id == "mmproj")
        .expect("mmproj field present in expert mode")
}

#[tokio::test]
async fn test_mmproj_enter_opens_picker() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::LlmSettings;
    app.settings_state.expert_mode = true;
    app.settings_state.settings_selected_idx = mmproj_idx(&app);

    let key = make_key(KeyCode::Enter);
    handle_key(&mut app, key).await;

    let picker = app.list_picker.expect("mmproj picker opened");
    assert_eq!(picker.kind, ListPickerKind::Mmproj);
    // "None" is always first, then the "No offload" checkbox.
    assert!(!picker.entries.is_empty());
    assert_eq!(picker.entries[0].value, "");
    assert_eq!(
        picker.entries[1].checkbox,
        Some(app.settings.mmproj_no_offload)
    );
    // With no projector configured the picker lands on the checkbox row.
    assert_eq!(picker.selected, 1);
}

#[tokio::test]
async fn test_mmproj_picker_is_rooted_at_the_model_directory() {
    let dir = std::env::temp_dir().join(format!(
        "llm-manager-mmproj-dir-root-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let projector = dir.join("mmproj-F16.gguf");
    std::fs::write(&projector, b"x").expect("write projector");

    let mut app = make_app();
    app.ui.active_panel = ActivePanel::LlmSettings;
    app.settings_state.expert_mode = true;
    // The selected model sits next to the projector.
    app.models = vec![DiscoveredModel {
        path: dir.join("Qwen2-VL-Q4_K_M.gguf"),
        name: "Qwen2-VL-Q4_K_M.gguf".into(),
        file_size: 1000,
        display_name: "Qwen2-VL-Q4_K_M.gguf".into(),
        pipeline_tag: None,
        capabilities: vec![],
    }];
    app.selected_model_idx = Some(0);
    app.settings_state.settings_selected_idx = mmproj_idx(&app);

    handle_key(&mut app, make_key(KeyCode::Enter)).await;

    let picker = app.list_picker.expect("mmproj picker opened");
    assert_eq!(picker.kind, ListPickerKind::Mmproj);
    let values: Vec<&str> = picker.entries.iter().map(|e| e.value.as_str()).collect();
    assert!(
        values.contains(&projector.to_string_lossy().as_ref()),
        "the sibling projector is offered: {values:?}"
    );
    // "None" + the checkbox lead the list; the model's own directory is
    // scanned first, so its projector follows.
    assert_eq!(picker.entries[2].primary, "mmproj-F16.gguf");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_mmproj_picker_selecting_none_clears() {
    let mut app = make_app();
    app.settings.mmproj = Some(std::path::PathBuf::from("/models/mmproj-F16.gguf"));
    app.list_picker = Some(ListPicker {
        kind: ListPickerKind::Mmproj,
        entries: vec![ListPickerEntry::with_value("None", String::new())],
        selected: 0,
        ..Default::default()
    });

    let key = make_key(KeyCode::Enter);
    handle_key(&mut app, key).await;

    assert_eq!(app.settings.mmproj, None);
    assert!(app.list_picker.is_none(), "picker closes on commit");
}

#[tokio::test]
async fn test_mmproj_picker_selecting_file_sets_path() {
    let mut app = make_app();
    let path = std::env::temp_dir().join("llm-manager-mmproj-pick-test.gguf");
    std::fs::write(&path, b"x").expect("write temp file");

    app.list_picker = Some(ListPicker {
        kind: ListPickerKind::Mmproj,
        entries: vec![
            ListPickerEntry::with_value("None", String::new()),
            ListPickerEntry {
                primary: "mmproj-F16.gguf".into(),
                secondary: Some("1.0 B".into()),
                value: path.to_string_lossy().to_string(),
                checkbox: None,
            },
        ],
        selected: 1,
        ..Default::default()
    });

    let key = make_key(KeyCode::Enter);
    handle_key(&mut app, key).await;

    assert_eq!(app.settings.mmproj.as_deref(), Some(path.as_path()));
    assert!(app.list_picker.is_none());

    let _ = std::fs::remove_file(&path);
}

/// The picker always lists the "No offload" checkbox row, even with no
/// projector selected.
#[tokio::test]
async fn test_mmproj_picker_lists_checkbox_without_projector() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::LlmSettings;
    app.settings_state.expert_mode = true;
    app.settings_state.settings_selected_idx = mmproj_idx(&app);
    assert!(app.settings.mmproj.is_none());

    handle_key(&mut app, make_key(KeyCode::Enter)).await;

    let picker = app.list_picker.expect("mmproj picker opened");
    let checkbox = picker
        .entries
        .iter()
        .find(|e| e.value == llm_manager::tui::settings::MMPROJ_NO_OFFLOAD_VALUE)
        .expect("the no-offload checkbox is listed even with no projector");
    assert_eq!(checkbox.checkbox, Some(app.settings.mmproj_no_offload));
}

/// Enter on the checkbox row flips the setting in place and keeps the picker open.
#[tokio::test]
async fn test_mmproj_checkbox_toggles_and_keeps_picker_open() {
    let mut app = make_app();
    let was_no_offload = app.settings.mmproj_no_offload;
    app.list_picker = Some(ListPicker {
        kind: ListPickerKind::Mmproj,
        entries: vec![
            ListPickerEntry::with_value("None", String::new()),
            ListPickerEntry {
                primary: "No offload".into(),
                secondary: None,
                value: llm_manager::tui::settings::MMPROJ_NO_OFFLOAD_VALUE.to_string(),
                checkbox: Some(was_no_offload),
            },
        ],
        selected: 1,
        ..Default::default()
    });

    handle_key(&mut app, make_key(KeyCode::Enter)).await;

    assert_eq!(app.settings.mmproj_no_offload, !was_no_offload);
    let picker = app
        .list_picker
        .as_ref()
        .expect("picker stays open after a toggle");
    assert_eq!(picker.selected, 1);
    assert_eq!(picker.entries[1].checkbox, Some(!was_no_offload));

    // Space toggles as well.
    handle_key(&mut app, make_key(KeyCode::Char(' '))).await;
    assert_eq!(app.settings.mmproj_no_offload, was_no_offload);
    assert!(app.list_picker.is_some());
}

/// Space only toggles checkbox rows: on a plain row it does not commit.
#[tokio::test]
async fn test_mmproj_space_is_inert_on_a_plain_row() {
    let mut app = make_app();
    app.list_picker = Some(ListPicker {
        kind: ListPickerKind::Mmproj,
        entries: vec![
            ListPickerEntry::with_value("None", String::new()),
            ListPickerEntry {
                primary: "No offload".into(),
                secondary: None,
                value: llm_manager::tui::settings::MMPROJ_NO_OFFLOAD_VALUE.to_string(),
                checkbox: Some(true),
            },
        ],
        selected: 0,
        ..Default::default()
    });

    handle_key(&mut app, make_key(KeyCode::Char(' '))).await;

    assert!(app.list_picker.is_some(), "Space must not close the picker");
    assert_eq!(app.settings.mmproj, None);
    assert!(app.settings.mmproj_no_offload);
}

/// Picking a projector still closes the picker and leaves the checkbox state alone.
#[tokio::test]
async fn test_mmproj_picker_commit_leaves_checkbox_untouched() {
    let mut app = make_app();
    let path = std::env::temp_dir().join("llm-manager-mmproj-nooff-test.gguf");
    std::fs::write(&path, b"x").expect("write temp file");
    let was_no_offload = app.settings.mmproj_no_offload;

    app.list_picker = Some(ListPicker {
        kind: ListPickerKind::Mmproj,
        entries: vec![
            ListPickerEntry::with_value("None", String::new()),
            ListPickerEntry {
                primary: "No offload".into(),
                secondary: None,
                value: llm_manager::tui::settings::MMPROJ_NO_OFFLOAD_VALUE.to_string(),
                checkbox: Some(was_no_offload),
            },
            ListPickerEntry {
                primary: "mmproj-F16.gguf".into(),
                secondary: None,
                value: path.to_string_lossy().to_string(),
                checkbox: None,
            },
        ],
        selected: 2,
        ..Default::default()
    });

    handle_key(&mut app, make_key(KeyCode::Enter)).await;

    assert_eq!(app.settings.mmproj.as_deref(), Some(path.as_path()));
    assert_eq!(app.settings.mmproj_no_offload, was_no_offload);
    assert!(app.list_picker.is_none());

    let _ = std::fs::remove_file(&path);
}

#[tokio::test]
async fn test_mmproj_ctrl_e_clears() {
    let mut app = make_app();
    app.ui.active_panel = ActivePanel::LlmSettings;
    app.settings_state.expert_mode = true;
    app.settings_state.settings_selected_idx = mmproj_idx(&app);
    app.settings.mmproj = Some(std::path::PathBuf::from("/models/mmproj-F16.gguf"));

    let key = make_key_with_mod(KeyCode::Char('e'), KeyModifiers::CONTROL);
    handle_key(&mut app, key).await;

    assert_eq!(app.settings.mmproj, None);
}
