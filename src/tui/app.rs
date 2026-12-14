//! TUI application state and core update logic.
//!
//! Owns the [`App`] struct (defined in [`types`]) and its construction
//! ([`App::new`]) and update logic. The state is split into sub-structs
//! (see [`types`]); per-concern logic lives in submodules: [`async_ops`]
//! (async work such as downloads and server spawning), [`sync_ops`]
//! (synchronous operations), [`pickers`], [`profiles`], [`panels`],
//! [`help`], [`metadata`], [`pending_events`], and [`state`].

pub mod async_ops;
pub mod help;
pub mod metadata;
pub mod panels;
pub mod pending_events;
pub mod pickers;
pub mod profiles;
pub mod state;
pub mod sync_ops;
pub mod types;

// Re-export all types for backward compatibility
pub use types::*;

use crate::config::Config;
use crate::config::LogEntry;
use crate::config::physical_cores;
use std::collections::{HashMap, VecDeque};

// Import App from types submodule for impl block
pub use types::App;

impl App {
    pub fn new(config: Config) -> Self {
        let active_panel: types::ActivePanel = config.active_panel.into();
        let left_pct = config.left_pct;
        let server_settings_height = config.server_settings_height;
        let mut log = VecDeque::new();
        log.push_back(LogEntry::new(
            "Starting llm-manager...",
            crate::config::LogLevel::Info,
        ));

        // Log validation warnings before moving config
        let validation_warnings = config.validate();
        for w in &validation_warnings {
            log.push_back(LogEntry::new(
                format!("Config: {}", w.message),
                match w.severity {
                    crate::config::ValidationSeverity::Warning => crate::config::LogLevel::Warning,
                    crate::config::ValidationSeverity::Error => crate::config::LogLevel::Error,
                },
            ));
        }

        let settings: crate::models::ModelSettings =
            crate::models::ModelSettings::from_config(&config);
        let settings_clone = settings.clone();
        let server_mode = config.default.server_mode;
        let router_max_models = config.default.router_max_models;
        let (pending_tx, pending_rx) = tokio::sync::mpsc::channel(16);
        Self {
            running: true,
            config,
            models: Vec::new(),
            selected_model_idx: None,
            models_mode: types::ModelsMode::List {
                sort_by: crate::models::ListSort::Architecture,
            },
            settings: settings_clone,
            model_settings_cache: settings.clone(),
            model_states: Default::default(),
            metrics: Default::default(),
            max_threads: physical_cores(),
            server_mode,
            router_max_models,
            ws_server_handle: None,
            ws_shutdown_tx: None,
            background_tasks: Default::default(),
            pending_tx,
            pending_rx,
            server_ready: false,

            settings_state: SettingsState {
                settings_selected_idx: 0,
                server_settings_selected_idx: 0,
                server_settings_scroll_offset: 0,
                settings_edit_buffer: String::new(),
                settings_scroll_offset: 0,
                settings_render_cache: None,
                expert_mode: false,
                help_focus_time: None,
                help_visible: false,
                settings_version: 0,
            },
            picker: PickerState {
                host_picker_entries: Vec::new(),
                host_picker_selected: 0,
                host_picker_scroll_offset: 0,
                backend_picker_entries: Vec::new(),
                backend_picker_selected: 0,
                backend_picker_scroll_offset: 0,
                prompt_picker_entries: Vec::new(),
                prompt_picker_selected: 0,
                prompt_picker_scroll_offset: 0,
                profile_picker_entries: Vec::new(),
                profile_picker_selected: 0,
                profile_picker_scroll_offset: 0,
                profiles_scroll_offset: 0,
                system_prompt_presets_scroll_offset: 0,
                rpc_workers_selected_idx: 0,
                editing_rpc_worker: None,
                rpc_workers_scroll_offset: 0,
                rpc_worker_edit_buffer: String::new(),
                rpc_worker_edit_cursor_pos: 0,
                editing_rpc_worker_tensor_split: None,
                rpc_worker_tensor_split_buffer: String::new(),
                rpc_worker_tensor_split_cursor_pos: 0,
                readme_scroll_offset: 0,
                chat_template_picker_scroll_offset: 0,
                gpu_device_picker_scroll_offset: 0,
            },
            download: DownloadState {
                download_progress: Vec::new(),
                download_tx: None,
                download_rx: None,
                download_scroll_state: Default::default(),
                downloading: false,
            },
            server: ServerState {
                server_handle: None,
                metrics_task_handle: None,
                sync_task_handle: None,
                spawn_task_handle: None,
                bench_tune_task_handle: None,
                server_log_rx: None,
                api_log_rx: None,
                api_log_tx: None,
                metrics_rx: None,
                sync_rx: None,
                spawn_log_tx: None,
                metrics_model_name: std::sync::Arc::new(std::sync::Mutex::new(None)),
                loaded_model_names: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
                api_proxy_handle: None,
                stream_speed_tracker: None,
                metrics_tx: None,
                running_ws_port: None,
                running_ws_auth: None,
                running_server_tls: None,
                running_api_port: None,
                running_api_server_port: None,
                running_api_model: None,
                running_api_ws_port: None,
                running_api_ws_auth: None,
                running_api_chat_ui: None,
                running_api_transfer: None,
                running_server_tls_cfg: None,
                running_server_tls_cert_path: None,
                running_server_tls_key_path: None,
                cmd_display: None,
                spawned_settings: None,
                spawned_model_name: None,
                spawned_model_state: None,
                spawned_context_length: 0,
                server_exit_rx: None,
                server_exit_tx: None,
                api_load_error_tx: None,
                api_load_error_rx: None,
                api_shutdown_tx: None,
                web_search_config: std::sync::Arc::new(std::sync::RwLock::new(
                    crate::serve_api::WebSearchConfig {
                        engine: String::new(),
                        engine_url: String::new(),
                        enabled: false,
                        api_key: None,
                        memory_enabled: false,
                    },
                )),
                last_server_logs_tick: None,
                last_sync_tick: None,
                server_exit_cooldown_until: None,
            },
            bench_tune: BenchTuneState {
                bench_tune_progress: None,
                bench_tune_results: Vec::new(),
                bench_tune_running: false,
                bench_tune_config: None,
                bench_tune_rx: None,
                bench_tune_tx: None,
                bench_tune_output_view: None,
                bench_tune_cancel_tx: None,
                bench_tune_output_scroll: 0,
                bench_tune_output_h_scroll: 0,
                bench_tune_result_row: 0,
                bench_tune_table_state: Default::default(),
                bench_tune_output_index: 0,
            },
            log: LogState {
                log_entries: log,
                log_expanded: false,
                log_scroll_offset: 0,
                log_follow: true,
                log_total_lines: 0,
                log_inner_height: 0,
            },
            loading: LoadingState {
                loading_phases: Default::default(),
                last_active_phase: None,
                loading_progress: 0.0,
                progress_target: 0.0,
                load_progress: Default::default(),
                last_spinner_time: None,
                loading_spinner: 0,
                phase_start_time: None,
                model_total_layers: 0,
                model_hidden_size: 0,
                model_n_ctx_train: 0,
                model_n_head: 0,
                model_n_kv_head: 0,
                model_arch: Default::default(),
                vram_estimate: 0,
                optimal_ctx_size: 0,
                health_poll_handle: None,
                loading_completion_rx: None,
            },
            pending: PendingOperations {
                pending_api_load: None,
                pending_api_unload: None,
                pending_kill: None,
                backend_resolving: false,
                backend_resolve_handle: None,
                web_search_check_handle: None,
                active_model_hint_dirty: true,
                metrics_model_name_cache: None,
                metrics_model_name_last: None,
            },
            active_model_hint: None,
            active_settings_profiles: HashMap::new(),
            search: SearchState {
                local_filter: String::new(),
                filtering_local: false,
                search_results_idx: None,
                readme_cache: None,
                gguf_metadata_cache: Default::default(),
                search_input: None,
                gguf_naming_cache: Default::default(),
                list_sorted_indices: Vec::new(),
                list_sort_version: 0,
                last_list_sort_by: crate::models::ListSort::Name,
                last_list_filter: String::new(),
                last_loaded_models: Vec::new(),
                ctx_cache: HashMap::new(),
                ctx_cache_version: 0,
                downloaded_filenames: std::collections::HashSet::new(),
                query_regex_cache: None,
            },
            ui: UIState {
                active_panel,
                global_mode: types::GlobalMode::Normal,
                panel_visibility: 0b111111,
                panel_help: false,
                panel_help_offset: 0,
                toast_queue: Default::default(),
                resize_state: None,
                left_pct,
                server_settings_height,
                needs_full_redraw: false,
                needs_redraw: true,
                text_scrolls: Default::default(),
                metrics_changed: false,
                last_ws_broadcast: None,
            },
            edit: EditState {
                edit_cursor_pos: 0,
                tags_editing: false,
                tags_edit_buffer: String::new(),
                tags_selected_idx: None,
                tags_insert_mode: false,
                editing_preset: None,
            },
            list_picker: None,
        }
    }
}

impl App {
    const SCROLL_TICK_MS: u64 = 870;
    const SCROLL_HOLD_FRAMES: u8 = 5;

    pub fn tick_text_scrolls(&mut self) {
        let now = std::time::Instant::now();
        let mut changed = false;

        for state in self.ui.text_scrolls.values_mut() {
            // Skip invisible entries entirely
            if !state.visible {
                continue;
            }

            if state.max_offset == 0 {
                if state.offset != 0 {
                    state.offset = 0;
                    changed = true;
                }
                continue;
            }

            if now.duration_since(state.last_tick)
                >= std::time::Duration::from_millis(Self::SCROLL_TICK_MS)
            {
                // Handle window resize where the new visible width is smaller (max_offset shrinks)
                if state.offset > state.max_offset {
                    state.offset = state.max_offset;
                    state.direction = -1;
                    state.hold_count = Self::SCROLL_HOLD_FRAMES;
                }

                let prev_offset = state.offset;

                if state.offset == 0 && state.direction == -1 {
                    state.direction = 1;
                    state.hold_count = Self::SCROLL_HOLD_FRAMES;
                } else if state.offset == state.max_offset && state.direction == 1 {
                    state.direction = -1;
                    state.hold_count = Self::SCROLL_HOLD_FRAMES;
                }

                if state.hold_count > 0 {
                    state.hold_count -= 1;
                } else {
                    state.offset = if state.direction > 0 {
                        state.offset.saturating_add(1)
                    } else {
                        state.offset.saturating_sub(1)
                    };
                }

                state.last_tick = now;
                if state.offset != prev_offset {
                    changed = true;
                }
            }
        }

        if changed {
            self.ui.needs_redraw = true;
        }
    }

    pub fn tick_toasts(&mut self) {
        let mut changed = false;
        while let Some(toast) = self.ui.toast_queue.back() {
            if toast.is_expired() {
                self.ui.toast_queue.pop_back();
                changed = true;
            } else {
                break;
            }
        }
        if changed {
            self.ui.needs_redraw = true;
        }
    }

    pub fn add_toast(&mut self, text: impl Into<String>, level: crate::tui::toast::ToastLevel) {
        self.ui
            .toast_queue
            .push_front(crate::tui::toast::Toast::new(text, level));
        while self.ui.toast_queue.len() > crate::tui::toast::TOAST_MAX_ITEMS {
            self.ui.toast_queue.pop_back();
        }
        self.ui.needs_redraw = true;
    }

    pub fn dismiss_toast(&mut self) {
        self.ui.toast_queue.pop_front();
        self.ui.needs_redraw = true;
    }

    pub fn clear_toasts(&mut self) {
        if !self.ui.toast_queue.is_empty() {
            self.ui.toast_queue.clear();
            self.ui.needs_redraw = true;
        }
    }

    pub fn has_toasts(&self) -> bool {
        !self.ui.toast_queue.is_empty()
    }

    pub fn cleanup_text_scrolls(&mut self) {
        let model_names: std::collections::HashSet<&str> = self
            .models
            .iter()
            .map(|m| m.display_name.as_str())
            .collect();
        self.ui.text_scrolls.retain(|key, state| {
            if !state.visible {
                model_names.contains(key.as_str())
            } else {
                true
            }
        });
    }

    pub fn init_scrolls_for_models(&mut self) {
        self.cleanup_text_scrolls();
        use std::time::Instant;
        for model in &self.models {
            let key = model.display_name.clone();
            let max_offset = model.display_name.chars().count().saturating_sub(20);
            self.ui.text_scrolls.insert(
                key,
                TextScrollState {
                    offset: 0,
                    last_tick: Instant::now(),
                    direction: 1,
                    hold_count: 0,
                    max_offset,
                    visible: false,
                    cached_output: None,
                    cached_width: 0,
                    cached_offset: 0,
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::LoadProgress;

    fn make_app() -> App {
        let config = crate::config::Config {
            models_dirs: vec![],
            llama_server: std::path::PathBuf::new(),
            default: crate::config::DefaultParams::default(),
            model_overrides: crate::config::ModelConfigStore::new(),
            model_settings_profiles: crate::config::ModelSettingsStore::new(),
            profiles: crate::config::ProfileStore::new(),
            system_prompt_presets: crate::config::PresetStore::new(),
            rpc_workers: Vec::new(),
            search_limit: 50,
            active_panel: types::ActivePanel::Models.into(),
            left_pct: 55,
            server_settings_height: 9,
            language: "en".to_string(),
            onboarding_complete: false,
        };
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
        app.loading.phase_start_time = None;
        app
    }

    #[test]
    fn test_progress_server_starting() {
        let mut app = make_app();
        app.loading
            .loading_phases
            .insert(LoadingPhase::ServerStarting);
        app.loading.last_active_phase = Some(LoadingPhase::ServerStarting);
        app.compute_progress();
        assert!((app.loading.loading_progress - 0.08).abs() < 0.001);
    }

    #[test]
    fn test_progress_with_layers() {
        let mut app = make_app();
        app.loading
            .loading_phases
            .insert(LoadingPhase::ServerStarting);
        app.loading
            .loading_phases
            .insert(LoadingPhase::LoadingModel);
        app.loading.loading_phases.insert(LoadingPhase::LoadingMeta);
        app.loading
            .loading_phases
            .insert(LoadingPhase::LoadingTensors);
        app.loading.last_active_phase = Some(LoadingPhase::LoadingTensors);
        app.loading.load_progress.layers_loaded = Some(16);
        app.loading.load_progress.layers_total = Some(32);
        app.compute_progress();
        assert!((app.loading.loading_progress - 0.57).abs() < 0.01);
    }

    #[test]
    fn test_progress_complete() {
        let mut app = make_app();
        app.loading.loading_phases.insert(LoadingPhase::Complete);
        app.loading.last_active_phase = Some(LoadingPhase::Complete);
        app.compute_progress();
        assert!((app.loading.loading_progress - 1.0).abs() < 0.001);
    }

    #[test]
    fn test_progress_all_phases() {
        let mut app = make_app();
        app.loading
            .loading_phases
            .insert(LoadingPhase::ServerStarting);
        app.loading
            .loading_phases
            .insert(LoadingPhase::LoadingModel);
        app.loading.loading_phases.insert(LoadingPhase::LoadingMeta);
        app.loading
            .loading_phases
            .insert(LoadingPhase::LoadingTensors);
        app.loading
            .loading_phases
            .insert(LoadingPhase::ServerListening);
        app.loading.last_active_phase = Some(LoadingPhase::ServerListening);
        app.compute_progress();
        assert!((app.loading.loading_progress - 0.98).abs() < 0.01);
    }
}
