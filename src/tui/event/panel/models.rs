use crossterm::event::KeyCode;

use crate::models::ListSort;
use crate::models::SearchSort;
use crate::tui::app::pending_events::PendingEvent;
use crate::tui::app::{ActivePanel, App, GlobalMode, LoadingPhase, ModelsMode};

pub async fn handle_models_key(app: &mut App, key: crossterm::event::KeyEvent) {
    // ── Empty mode: discovery panel ───────────────────────────
    if matches!(app.models_mode, ModelsMode::Empty) {
        match key.code {
            // Enter or 's' → search HuggingFace
            KeyCode::Enter | KeyCode::Char('s') => {
                app.models_mode = ModelsMode::Search {
                    query: String::new(),
                    results: Vec::new(),
                    sort_by: SearchSort::Relevance,
                    show_readme: true,
                    page: 0,
                    loading: false,
                    has_more: true,
                };
                app.search.search_input = None;
                app.ui.active_panel = ActivePanel::Models;
                app.log.log_expanded = false;
                app.ui.panel_visibility &= !(((1 << 1) | (1 << 3) | (1 << 4) | (1 << 5)) as u8);
            }
            // 'b' → open directory picker to browse for GGUF files
            KeyCode::Char('b') => {
                let start = std::env::current_dir().unwrap_or_default();
                let entries =
                    crate::tui::event::overlay::directory_picker::browse_dir(&start, true);
                app.ui.global_mode = GlobalMode::DirectoryPicker {
                    title: crate::t!("models.empty_browse_title").to_string(),
                    entries,
                    selected: 0,
                    scroll_offset: 0,
                    current_path: start,
                    confirm_action: true,
                };
            }
            // 'd' → add models directory
            KeyCode::Char('d') => {
                let start = std::env::current_dir().unwrap_or_default();
                let entries =
                    crate::tui::event::overlay::directory_picker::browse_dir(&start, false);
                app.ui.global_mode = GlobalMode::DirectoryPicker {
                    title: crate::t!("models.empty_dir_title").to_string(),
                    entries,
                    selected: 0,
                    scroll_offset: 0,
                    current_path: start,
                    confirm_action: false,
                };
            }
            // 'r' → re-scan the models directories (e.g. after copying GGUF files)
            KeyCode::Char('r') => reload_models(app),
            _ => {}
        }
        return;
    }

    if app.search.filtering_local {
        match key.code {
            KeyCode::Esc => {
                app.search.filtering_local = false;
                app.search.local_filter.clear();
                app.invalidate_list_caches();
                app.on_model_selection_change();
            }
            KeyCode::Enter => {
                app.search.filtering_local = false;
            }
            KeyCode::Char(c) => {
                app.search.local_filter.push(c);
                app.invalidate_list_caches();
                app.on_model_selection_change();
            }
            KeyCode::Backspace => {
                app.search.local_filter.pop();
                app.invalidate_list_caches();
                app.on_model_selection_change();
            }
            _ => {}
        }
        return;
    }

    match key.code {
        // 'r' → re-scan the models directories known at startup
        KeyCode::Char('r')
            if !key
                .modifiers
                .contains(crossterm::event::KeyModifiers::CONTROL)
                && !key.modifiers.contains(crossterm::event::KeyModifiers::ALT) =>
        {
            reload_models(app);
        }
        KeyCode::Char('f') => {
            if matches!(app.models_mode, ModelsMode::List { .. }) {
                app.search.filtering_local = true;
                if app.selected_model_idx.is_none() {
                    let filtered = app.get_filtered_model_indices();
                    if !filtered.is_empty() {
                        app.selected_model_idx = Some(filtered[0]);
                        app.on_model_selection_change();
                    }
                }
            }
        }
        KeyCode::Up | KeyCode::Char('k') => {
            let sorted = if let ModelsMode::List { .. } = &app.models_mode {
                app.get_sorted_model_indices().to_vec()
            } else {
                let filtered = app.get_filtered_model_indices();
                get_sorted_indices(app, &filtered)
            };
            if let Some(idx) = app.selected_model_idx {
                if let Some(pos) = sorted.iter().position(|&i| i == idx) {
                    if pos > 0 {
                        app.selected_model_idx = Some(sorted[pos - 1]);
                        app.on_model_selection_change();
                    }
                } else if !sorted.is_empty() {
                    app.selected_model_idx = Some(sorted[0]);
                    app.on_model_selection_change();
                }
            } else if !sorted.is_empty() {
                app.selected_model_idx = Some(sorted[0]);
                app.on_model_selection_change();
            }
        }
        KeyCode::Down | KeyCode::Char('j') => {
            let sorted = if let ModelsMode::List { .. } = &app.models_mode {
                app.get_sorted_model_indices().to_vec()
            } else {
                let filtered = app.get_filtered_model_indices();
                get_sorted_indices(app, &filtered)
            };
            if let Some(idx) = app.selected_model_idx {
                if let Some(pos) = sorted.iter().position(|&i| i == idx) {
                    if pos + 1 < sorted.len() {
                        app.selected_model_idx = Some(sorted[pos + 1]);
                        app.on_model_selection_change();
                    }
                } else if !sorted.is_empty() {
                    app.selected_model_idx = Some(sorted[0]);
                    app.on_model_selection_change();
                }
            } else if !sorted.is_empty() {
                app.selected_model_idx = Some(sorted[0]);
                app.on_model_selection_change();
            }
        }
        KeyCode::Enter | KeyCode::Char('l')
            if !matches!(app.models_mode, ModelsMode::Files { .. }) =>
        {
            if app.pending.backend_resolving {
                app.add_log(
                    "Wait for backend installation to finish...",
                    crate::config::LogLevel::Info,
                );
                return;
            }
            if let Some(idx) = app.selected_model_idx {
                let model = app.models[idx].clone();
                let already_loaded = matches!(
                    app.model_states.get(&model.display_name),
                    Some(crate::models::ModelState::Loaded { .. })
                );
                if already_loaded {
                    app.add_log(
                        format!("{} is already loaded", model.display_name),
                        crate::config::LogLevel::Info,
                    );
                    return;
                }
                if matches!(
                    app.model_states.get(&model.display_name),
                    Some(crate::models::ModelState::Loading)
                ) {
                    app.add_log(
                        format!("{} is currently loading...", model.display_name),
                        crate::config::LogLevel::Info,
                    );
                    return;
                }

                app.update_model_metadata();
                let settings = if app.settings != app.model_settings_cache {
                    app.settings.clone()
                } else {
                    app.selected_model_settings()
                };

                if let Some(handle) = &app.server.server_handle
                    && !crate::backend::server::check_health(&handle.host, handle.port).await
                {
                    app.add_log(
                        "Router unresponsive, restarting...",
                        crate::config::LogLevel::Info,
                    );
                    if let Some(h) = app.server.server_handle.take() {
                        let _ = app
                            .pending_tx
                            .send(PendingEvent::KillHandle { handle: h })
                            .await;
                    }
                }

                if app.server_mode == crate::models::ServerMode::Normal {
                    if app
                        .model_states
                        .values()
                        .any(|s| matches!(s, crate::models::ModelState::Loaded { .. }))
                    {
                        app.add_log(
                            crate::t!("models.already_loaded"),
                            crate::config::LogLevel::Warning,
                        );
                        return;
                    }
                    if let Some(h) = app.server.server_handle.take() {
                        let _ = app
                            .pending_tx
                            .send(PendingEvent::KillHandle { handle: h })
                            .await;
                    }
                    app.clear_toasts();
                    let _ = app
                        .pending_tx
                        .send(PendingEvent::Spawn {
                            model: Some(model.clone()),
                            settings: Box::new(settings),
                        })
                        .await;
                    app.loading.loading_phases =
                        std::iter::once(LoadingPhase::ServerStarting).collect();
                    app.loading.last_active_phase = Some(LoadingPhase::ServerStarting);
                    app.loading.loading_progress = 0.25;
                    app.add_log(
                        format!("Starting server with {}...", model.display_name),
                        crate::config::LogLevel::Info,
                    );
                    return;
                }

                if app.server.server_handle.is_none() {
                    // Start server (with model in CLI for normal mode, without model for router mode)
                    app.clear_toasts();

                    if app.server_mode == crate::models::ServerMode::BenchTune {
                        let bench_tune_config = crate::models::BenchTuneConfig::new(
                            model.path.clone(),
                            3, // Default iterations
                            crate::models::BENCHMARK_PROMPT.to_string(),
                        );
                        app.ui.global_mode = crate::tui::app::GlobalMode::BenchTuneSetup {
                            config: bench_tune_config,
                            selected_idx: 0,
                            editing_field: None,
                            field_edit_buffer: String::new(),
                            field_edit_cursor: 0,
                            editing_param: false,
                            editing_param_field: 0,
                            param_edit_buffer: String::new(),
                            param_edit_cursor_pos: 0,
                            show_matrix: false,
                            matrix_scroll: 0,
                        };
                        return;
                    }
                    if app.server_mode == crate::models::ServerMode::Router {
                        // Router mode: start server without a model, then load via /load API
                        let _ = app
                            .pending_tx
                            .send(PendingEvent::Spawn {
                                model: None,
                                settings: Box::new(settings.clone()),
                            })
                            .await;
                        // Queue the load so it triggers once server is ready
                        app.pending.pending_api_load = Some(model.display_name.clone());
                        app.loading.loading_phases =
                            std::iter::once(LoadingPhase::ServerStarting).collect();
                        app.loading.last_active_phase = Some(LoadingPhase::ServerStarting);
                        app.loading.loading_progress = 0.25;
                        app.add_log(
                            "Starting router server...".to_string(),
                            crate::config::LogLevel::Info,
                        );
                    } else {
                        // Normal mode: start server WITH the specific model directly
                        let _ = app
                            .pending_tx
                            .send(PendingEvent::Spawn {
                                model: Some(model.clone()),
                                settings: Box::new(settings),
                            })
                            .await;
                        app.loading.loading_phases =
                            std::iter::once(LoadingPhase::ServerStarting).collect();
                        app.loading.last_active_phase = Some(LoadingPhase::ServerStarting);
                        app.loading.loading_progress = 0.25;
                        app.add_log(
                            format!("Starting server with {}...", model.display_name),
                            crate::config::LogLevel::Info,
                        );
                    }
                } else {
                    // Server already running in router mode, load via API

                    // Check if we reached the limit of models to load (based on Max Concurrent Predictions)
                    let active_count = app
                        .model_states
                        .values()
                        .filter(|s| {
                            matches!(
                                s,
                                crate::models::ModelState::Loaded { .. }
                                    | crate::models::ModelState::Loading
                            )
                        })
                        .count();

                    if let Some(max) = app.settings.max_concurrent_predictions
                        && active_count as u32 >= max
                    {
                        app.add_log(format!("Limit reached: already {} model(s) loaded (Max Concurrent Predictions limit: {})", active_count, max), crate::config::LogLevel::Warning);
                        return;
                    }

                    app.clear_toasts();
                    app.pending.pending_api_load = Some(model.display_name.clone());
                    app.loading.loading_phases =
                        std::iter::once(LoadingPhase::LoadingModel).collect();
                    app.loading.last_active_phase = Some(LoadingPhase::LoadingModel);
                    app.loading.loading_progress = 0.5;
                    app.add_log(
                        format!("Loading {} via API...", model.display_name),
                        crate::config::LogLevel::Info,
                    );
                }
            }
        }
        KeyCode::Char('u') => {
            if let Some(idx) = app.selected_model_idx {
                let model = app.models[idx].clone();
                if let Some(crate::models::ModelState::Loaded { .. }) =
                    app.model_states.get(&model.display_name)
                {
                    app.ui.global_mode = GlobalMode::Confirmation {
                        selected: false,
                        kind: crate::tui::app::ConfirmationKind::Unload,
                        display_name: model.display_name.clone(),
                        detail: Some(model.path.to_string_lossy().to_string()),
                    };
                    app.pending.pending_api_unload = Some(model.display_name.clone());
                } else if let Some(crate::models::ModelState::Failed { .. }) =
                    app.model_states.get(&model.display_name)
                {
                    app.model_states.insert(
                        model.display_name.clone(),
                        crate::models::ModelState::Available,
                    );
                    app.pending.active_model_hint_dirty = true;
                    app.ui.needs_redraw = true;
                    app.add_log(
                        format!("Cleared failure for {}", model.display_name),
                        crate::config::LogLevel::Info,
                    );
                } else {
                    app.add_log(
                        format!("{} is not loaded", model.display_name),
                        crate::config::LogLevel::Warning,
                    );
                }
            } else if app.server.server_handle.is_some() {
                app.add_log(
                    "Select a loaded model to unload",
                    crate::config::LogLevel::Warning,
                );
            } else if app.server_mode == crate::models::ServerMode::Router {
                // Router mode: no server running, no model loaded — fine
            } else {
                app.add_log(
                    "No model is currently loaded",
                    crate::config::LogLevel::Warning,
                );
            }
        }
        KeyCode::Delete if app.ui.active_panel == crate::tui::app::ActivePanel::Models => {
            if let Some(model) = app.selected_model() {
                let display_name = model.display_name.clone();
                let path_str = model.path.to_string_lossy().to_string();
                app.ui.global_mode = GlobalMode::Confirmation {
                    selected: false,
                    kind: crate::tui::app::ConfirmationKind::Delete,
                    display_name: display_name.clone(),
                    detail: Some(path_str),
                };
                app.add_log(
                    format!("Delete confirmation for {} shown", display_name),
                    crate::config::LogLevel::Info,
                );
            } else {
                app.add_log(
                    "No model selected to delete",
                    crate::config::LogLevel::Warning,
                );
            }
        }
        KeyCode::Char('d')
            if key
                .modifiers
                .contains(crossterm::event::KeyModifiers::CONTROL) =>
        {
            if app.ui.active_panel != crate::tui::app::ActivePanel::Models {
                app.add_log(
                    "Press ⇥ to switch to Models panel, then ^D or Del to delete",
                    crate::config::LogLevel::Warning,
                );
                return;
            }
            if let Some(model) = app.selected_model() {
                let display_name = model.display_name.clone();
                let path_str = model.path.to_string_lossy().to_string();
                app.ui.global_mode = GlobalMode::Confirmation {
                    selected: false,
                    kind: crate::tui::app::ConfirmationKind::Delete,
                    display_name: display_name.clone(),
                    detail: Some(path_str),
                };
                app.add_log(
                    format!("Delete confirmation for {} shown", display_name),
                    crate::config::LogLevel::Info,
                );
            } else {
                app.add_log(
                    "No model selected to delete",
                    crate::config::LogLevel::Warning,
                );
            }
        }
        _ => {}
    }
}

fn reload_models(app: &mut App) {
    app.reload_models();
    app.add_log(
        crate::t_fmt!("log.models_reloaded", app.models.len()),
        crate::config::LogLevel::Info,
    );
}

fn get_sorted_indices(app: &App, filtered: &[usize]) -> Vec<usize> {
    let sort_by = match &app.models_mode {
        ModelsMode::List { sort_by } => *sort_by,
        _ => ListSort::Name,
    };

    let mut sorted = filtered.to_vec();
    sorted.sort_by(|&a, &b| {
        let model_a = &app.models[a];
        let model_b = &app.models[b];
        match sort_by {
            ListSort::Name => model_a.display_name.cmp(&model_b.display_name),
            ListSort::Status => {
                let state_a = app.model_states.get(&model_a.display_name);
                let state_b = app.model_states.get(&model_b.display_name);
                let prio_a = match state_a {
                    Some(crate::models::ModelState::Loaded { .. }) => 3,
                    Some(crate::models::ModelState::Loading) => 2,
                    Some(crate::models::ModelState::Benchmarking) => 1,
                    _ => 0,
                };
                let prio_b = match state_b {
                    Some(crate::models::ModelState::Loaded { .. }) => 3,
                    Some(crate::models::ModelState::Loading) => 2,
                    Some(crate::models::ModelState::Benchmarking) => 1,
                    _ => 0,
                };
                prio_b.cmp(&prio_a)
            }
            ListSort::Params => {
                let ka = &*model_a.path.to_string_lossy();
                let kb = &*model_b.path.to_string_lossy();
                let meta_a = app.search.gguf_metadata_cache.get(ka);
                let meta_b = app.search.gguf_metadata_cache.get(kb);
                let val_a = meta_a
                    .map(|m| {
                        let trimmed = m.model_parameters.trim();
                        let num_str = trimmed.trim_end_matches(['B', 'b']).trim();
                        num_str.parse::<f64>().unwrap_or(0.0)
                    })
                    .unwrap_or(0.0);
                let val_b = meta_b
                    .map(|m| {
                        let trimmed = m.model_parameters.trim();
                        let num_str = trimmed.trim_end_matches(['B', 'b']).trim();
                        num_str.parse::<f64>().unwrap_or(0.0)
                    })
                    .unwrap_or(0.0);
                val_b
                    .partial_cmp(&val_a)
                    .unwrap_or(std::cmp::Ordering::Equal)
            }
            ListSort::Qual => {
                let ka = &*model_a.path.to_string_lossy();
                let kb = &*model_b.path.to_string_lossy();
                let meta_a = app.search.gguf_metadata_cache.get(ka);
                let meta_b = app.search.gguf_metadata_cache.get(kb);
                let rank_a = meta_a.map(|m| m.quality_rank).unwrap_or(0);
                let rank_b = meta_b.map(|m| m.quality_rank).unwrap_or(0);
                rank_b.cmp(&rank_a)
            }
            ListSort::Context => {
                let ctx_a = app
                    .search
                    .ctx_cache
                    .get(&model_a.display_name)
                    .map(|(c, _, _)| *c)
                    .unwrap_or(0);
                let ctx_b = app
                    .search
                    .ctx_cache
                    .get(&model_b.display_name)
                    .map(|(c, _, _)| *c)
                    .unwrap_or(0);
                ctx_b.cmp(&ctx_a)
            }
            ListSort::Architecture => {
                let ka = &*model_a.path.to_string_lossy();
                let kb = &*model_b.path.to_string_lossy();
                let meta_a = app.search.gguf_metadata_cache.get(ka);
                let meta_b = app.search.gguf_metadata_cache.get(kb);
                let arch_a = meta_a.map(|m| m.arch.clone()).unwrap_or_default();
                let arch_b = meta_b.map(|m| m.arch.clone()).unwrap_or_default();
                arch_b.cmp(&arch_a)
            }
        }
    });
    // Keep the loaded model at the top of the list, whatever the sort order
    // (stable pass: the sorted order is preserved within each group).
    sorted.sort_by_key(|&i| !app.is_model_loaded(&app.models[i].display_name));
    sorted
}
