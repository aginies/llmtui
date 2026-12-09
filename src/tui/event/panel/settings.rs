use crossterm::event::{KeyCode, KeyModifiers};

use super::super::helpers::{mark_settings_dirty, sync_global_settings};
use crate::models::CacheQuantType;
use crate::tui::app::{App, GlobalMode, ListPicker, ListPickerEntry, ListPickerKind};
use crate::tui::settings;

fn cycle_cache_type(field: &mut Option<CacheQuantType>) {
    *field = Some(field.take().unwrap_or(CacheQuantType::F16).next());
}

pub fn handle_settings_key(app: &mut App, key: crossterm::event::KeyEvent) {
    let idx = app.settings_state.settings_selected_idx;

    // Build the field list
    let fields = settings::filtered_fields(app.settings_state.expert_mode, &app.settings);
    let field = fields.get(idx);
    let field_id = field.map(|f| f.id);

    // ── Navigation (highest priority for core interaction) ───────────────────

    match key.code {
        KeyCode::Up | KeyCode::Char('k') => {
            if !app.settings_state.settings_edit_buffer.is_empty() {
                app.settings_state.settings_edit_buffer.clear();
            } else {
                app.settings_state.settings_selected_idx =
                    app.settings_state.settings_selected_idx.saturating_sub(1);
            }
            app.settings_state.help_focus_time = Some(tokio::time::Instant::now());
            app.settings_state.help_visible = false;
            mark_settings_dirty(app, false);
            return;
        }
        KeyCode::Down | KeyCode::Char('j') => {
            if !app.settings_state.settings_edit_buffer.is_empty() {
                app.settings_state.settings_edit_buffer.clear();
            } else {
                let count = fields.len();
                app.settings_state.settings_selected_idx =
                    (app.settings_state.settings_selected_idx + 1).min(count.saturating_sub(1));
            }
            app.settings_state.help_focus_time = Some(tokio::time::Instant::now());
            app.settings_state.help_visible = false;
            mark_settings_dirty(app, false);
            return;
        }
        KeyCode::PageDown | KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            if !app.settings_state.settings_edit_buffer.is_empty() {
                app.settings_state.settings_edit_buffer.clear();
            } else {
                let count = fields.len();
                app.settings_state.settings_selected_idx =
                    (app.settings_state.settings_selected_idx + 10).min(count.saturating_sub(1));
            }
            app.settings_state.help_focus_time = Some(tokio::time::Instant::now());
            app.settings_state.help_visible = false;
            mark_settings_dirty(app, false);
            return;
        }
        KeyCode::PageUp | KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            if !app.settings_state.settings_edit_buffer.is_empty() {
                app.settings_state.settings_edit_buffer.clear();
            } else {
                app.settings_state.settings_selected_idx =
                    app.settings_state.settings_selected_idx.saturating_sub(10);
            }
            app.settings_state.help_focus_time = Some(tokio::time::Instant::now());
            app.settings_state.help_visible = false;
            mark_settings_dirty(app, false);
            return;
        }
        KeyCode::PageDown => {
            app.settings_state.settings_scroll_offset =
                app.settings_state.settings_scroll_offset.saturating_add(5);
            app.settings_state.settings_selected_idx =
                app.settings_state.settings_selected_idx.saturating_add(5);
            let count = fields.len();
            if app.settings_state.settings_selected_idx >= count {
                app.settings_state.settings_selected_idx = count.saturating_sub(1);
            }
            app.settings_state.help_focus_time = Some(tokio::time::Instant::now());
            app.settings_state.help_visible = false;
            mark_settings_dirty(app, false);
            return;
        }
        KeyCode::PageUp => {
            app.settings_state.settings_scroll_offset =
                app.settings_state.settings_scroll_offset.saturating_sub(5);
            app.settings_state.settings_selected_idx =
                app.settings_state.settings_selected_idx.saturating_sub(5);
            app.settings_state.help_focus_time = Some(tokio::time::Instant::now());
            app.settings_state.help_visible = false;
            mark_settings_dirty(app, false);
            return;
        }
        _ => {}
    }

    // ── Global shortcuts ─────────────────────────────────────────────────────

    // Ctrl+S: save settings (to the active profile if one is selected)
    if key.code == KeyCode::Char('s')
        && key.modifiers.contains(KeyModifiers::CONTROL)
        && !key.modifiers.contains(KeyModifiers::SHIFT)
    {
        app.save_current_settings();
        return;
    }

    // Ctrl+T: open per-model settings profile picker.
    // The "+ New profile" entry inside it opens the save-as-profile dialog
    // (Ctrl+Shift+S is unusable: terminals send the same byte as Ctrl+S).
    if key.code == KeyCode::Char('t') && key.modifiers.contains(KeyModifiers::CONTROL) {
        app.open_model_settings_picker();
        return;
    }

    // Ctrl+R: reset settings
    if key.code == KeyCode::Char('r') && key.modifiers.contains(KeyModifiers::CONTROL) {
        if app.is_settings_dirty() {
            app.ui.global_mode = GlobalMode::Confirmation {
                selected: false,
                kind: crate::tui::app::ConfirmationKind::Reset,
                display_name: String::new(),
                detail: None,
            };
            return;
        } else {
            app.reset_to_defaults();
            return;
        }
    }

    // Ctrl+E: toggle field (use SettingField if available)
    if key.code == KeyCode::Char('e') && key.modifiers.contains(KeyModifiers::CONTROL) {
        if let Some(f) = field {
            f.ctrl_e_toggle(&mut app.settings);
        }
        mark_settings_dirty(app, true);
        sync_global_settings(app);
        return;
    }

    // ── Field-specific handlers (match on field id) ─────────────────────────

    // System Prompt: open picker modal on Enter
    if field_id == Some("system_prompt_preset_name") && key.code == KeyCode::Enter {
        app.picker.prompt_picker_entries = app
            .config
            .merged_presets()
            .iter()
            .map(|p| (p.name.clone(), p.description.clone()))
            .collect();
        app.picker.prompt_picker_selected = app
            .picker
            .prompt_picker_entries
            .iter()
            .position(|(name, _)| name == &app.settings.system_prompt_preset_name)
            .unwrap_or(0);
        app.ui.global_mode = GlobalMode::PromptPicker {
            entries: app.picker.prompt_picker_entries.clone(),
            selected: app.picker.prompt_picker_selected,
            editing: false,
            edit_buffer: String::new(),
            edit_cursor_pos: 0,
            confirm_delete: false,
        };
        return;
    }

    // GPU Layers: arrow keys cycle Auto → 1 → 2 → ... → N → All → Auto
    if field_id == Some("gpu_layers_mode") {
        if !app.settings_state.settings_edit_buffer.is_empty() {
            app.settings_state.settings_edit_buffer.clear();
        } else if key.code == KeyCode::Enter {
            match &app.settings.gpu_layers_mode {
                crate::models::GpuLayersMode::Specific(n) => {
                    app.settings_state.settings_edit_buffer = n.to_string();
                }
                _ => {
                    let total = app.loading.model_total_layers;
                    app.settings.gpu_layers_mode =
                        crate::models::GpuLayersMode::Specific(total.clamp(1, 256));
                    mark_settings_dirty(app, true);
                }
            }
            return;
        } else if key.code == KeyCode::Left {
            let total = app.loading.model_total_layers;
            app.settings.gpu_layers_mode = match &app.settings.gpu_layers_mode {
                crate::models::GpuLayersMode::Auto => {
                    crate::models::GpuLayersMode::Specific(total.clamp(1, 256))
                }
                crate::models::GpuLayersMode::Specific(0) => crate::models::GpuLayersMode::Auto,
                crate::models::GpuLayersMode::Specific(n) if *n == 1 => {
                    crate::models::GpuLayersMode::Specific(0)
                }
                crate::models::GpuLayersMode::Specific(n) => {
                    crate::models::GpuLayersMode::Specific(n - 1)
                }
                crate::models::GpuLayersMode::All => {
                    let max = total.clamp(1, 256);
                    crate::models::GpuLayersMode::Specific(max)
                }
            };
            mark_settings_dirty(app, true);
            return;
        } else if key.code == KeyCode::Right {
            let total = app.loading.model_total_layers;
            app.settings.gpu_layers_mode = match &app.settings.gpu_layers_mode {
                crate::models::GpuLayersMode::Auto => crate::models::GpuLayersMode::Specific(1),
                crate::models::GpuLayersMode::Specific(n) if *n == total => {
                    crate::models::GpuLayersMode::All
                }
                crate::models::GpuLayersMode::Specific(n) => {
                    crate::models::GpuLayersMode::Specific(n + 1)
                }
                crate::models::GpuLayersMode::All => crate::models::GpuLayersMode::Auto,
            };
            mark_settings_dirty(app, true);
            return;
        }
    }

    // Tensor Split: open the picker on Enter (auto / equal / manual)
    if field_id == Some("tensor_split")
        && key.code == KeyCode::Enter
        && app.settings_state.settings_edit_buffer.is_empty()
    {
        let vram = crate::backend::hardware::gpu_vram_gib_cached(
            std::time::Duration::from_secs(30),
            app.settings.backend,
        );
        let raw_entries = settings::tensor_split_entries(&vram, &app.settings.tensor_split);
        let entries: Vec<ListPickerEntry> = raw_entries
            .iter()
            .map(|(label, value)| {
                ListPickerEntry::with_value(value.clone(), format!("{}: {value}", label))
            })
            .collect();
        let selected = raw_entries
            .iter()
            .position(|(_, v)| v == &app.settings.tensor_split)
            .unwrap_or(raw_entries.len() - 1);
        app.list_picker = Some(ListPicker {
            kind: ListPickerKind::TensorSplit,
            entries,
            selected,
            ..Default::default()
        });
        mark_settings_dirty(app, false);
        return;
    }

    // Flash Attention: toggle on Enter
    if field_id == Some("flash_attn") && key.code == KeyCode::Enter {
        app.settings.flash_attn = !app.settings.flash_attn;
        mark_settings_dirty(app, true);
        return;
    }

    // Cont Batching: toggle on Enter
    if field_id == Some("cont_batching") && key.code == KeyCode::Enter {
        app.settings.cont_batching = !app.settings.cont_batching;
        mark_settings_dirty(app, true);
        return;
    }

    // Chat Template: open picker on Enter
    if field_id == Some("chat_template") && key.code == KeyCode::Enter {
        let entries: Vec<String> = crate::models::get_available_chat_templates();
        let current = app.settings.chat_template.as_deref();
        let current_auto = app.settings.auto_chat_template;
        let selected = if current_auto {
            0 // "Auto (detect)" is first
        } else if current.is_none() {
            entries.len() - 1 // "None" is last
        } else if let Some(template) = current {
            if template.ends_with(".jinja") {
                entries.len() - 2 // "Select a Template file..." is second to last (before "None")
            } else {
                entries.iter().position(|e| e == template).unwrap_or(0)
            }
        } else {
            0
        };
        app.ui.global_mode = GlobalMode::ChatTemplatePicker { entries, selected };
        mark_settings_dirty(app, false);
        return;
    }

    // MMProj: open the projector picker on Enter, rooted at the selected
    // model's own directory so its sibling projector is listed first.
    if field_id == Some("mmproj")
        && key.code == KeyCode::Enter
        && app.settings_state.settings_edit_buffer.is_empty()
    {
        let model_dir = app.selected_model().and_then(|m| m.path.parent());
        let entries = settings::mmproj_entries(
            model_dir,
            &app.config.models_dirs,
            app.settings.mmproj_no_offload,
        );
        let selected = match app.settings.mmproj.as_deref() {
            // No projector yet: land on the checkbox row so the offload option
            // is one Enter away.
            None => 1,
            Some(p) => {
                let want = p.to_string_lossy().to_string();
                entries.iter().position(|e| e.value == want).unwrap_or(1)
            }
        };
        app.list_picker = Some(ListPicker {
            kind: ListPickerKind::Mmproj,
            entries,
            selected,
            ..Default::default()
        });
        mark_settings_dirty(app, false);
        return;
    }

    // GPU Devices: open the multi-select picker on Enter. Devices are listed
    // asynchronously (llama-server --list-devices) and filled in via the
    // pending channel.
    if field_id == Some("devices") && key.code == KeyCode::Enter {
        let backend = app.settings.backend;
        let version = app.settings.get_active_backend_version().cloned();
        let rocm = app.settings.llama_cpp_strix_halo_rocm.clone();
        let current_devices = app.settings.devices.clone();
        let tx = app.pending_tx.clone();

        app.ui.global_mode = GlobalMode::GpuDevicePicker {
            entries: Vec::new(),
            selected: 0,
            checked: Vec::new(),
            loading: true,
            error: None,
        };
        app.picker.gpu_device_picker_scroll_offset = 0;

        tokio::spawn(async move {
            match crate::backend::hardware::list_devices(
                backend,
                version.as_deref(),
                rocm.as_deref(),
            )
            .await
            {
                Ok(devices) => {
                    let entries: Vec<(String, String)> = std::iter::once((
                        crate::t!("dialog.gpu_devices.default").to_string(),
                        crate::t!("dialog.gpu_devices.default_hint").to_string(),
                    ))
                    .chain(devices.into_iter().map(|d| (d.name, d.info)))
                    .collect();
                    let mut checked = vec![false; entries.len()];
                    for (i, entry) in entries.iter().enumerate() {
                        if i > 0 && current_devices.contains(&entry.0) {
                            checked[i] = true;
                        }
                    }
                    let _ = tx.try_send(
                        crate::tui::app::pending_events::PendingEvent::GpuDevicesLoaded {
                            entries,
                            checked,
                        },
                    );
                }
                Err(e) => {
                    let _ = tx.try_send(
                        crate::tui::app::pending_events::PendingEvent::GpuDevicesError {
                            message: e.to_string(),
                        },
                    );
                }
            }
        });
        mark_settings_dirty(app, false);
        return;
    }

    // Fit: toggle on Enter
    if field_id == Some("fit") && key.code == KeyCode::Enter {
        app.settings.fit = !app.settings.fit;
        mark_settings_dirty(app, true);
        return;
    }

    // KV Cache Offload: toggle on Enter
    if field_id == Some("kv_cache_offload") && key.code == KeyCode::Enter {
        app.settings.kv_cache_offload = !app.settings.kv_cache_offload;
        mark_settings_dirty(app, true);
        return;
    }

    // Cache Type K/V: cycle on Enter with empty buffer
    if key.code == KeyCode::Enter {
        if field_id == Some("cache_type_k") {
            cycle_cache_type(&mut app.settings.cache_type_k);
            mark_settings_dirty(app, true);
            return;
        }
        if field_id == Some("cache_type_v") {
            cycle_cache_type(&mut app.settings.cache_type_v);
            mark_settings_dirty(app, true);
            return;
        }
    }

    // Unified KV: toggle on Enter
    if field_id == Some("uniform_cache") && key.code == KeyCode::Enter {
        app.settings.uniform_cache = !app.settings.uniform_cache;
        mark_settings_dirty(app, true);
        return;
    }

    // SWA Full Cache: toggle on Enter
    if field_id == Some("swa_full") && key.code == KeyCode::Enter {
        app.settings.swa_full = !app.settings.swa_full;
        mark_settings_dirty(app, true);
        return;
    }

    // Max Concurrent Pred: Enter with empty buffer opens picker modal
    if field_id == Some("max_concurrent_predictions") && key.code == KeyCode::Enter {
        let current = app
            .settings
            .max_concurrent_predictions
            .map(|v| v.to_string())
            .unwrap_or_else(|| "1".to_string());
        app.ui.global_mode = GlobalMode::MaxConcurrentPicker { value: current };
        mark_settings_dirty(app, false);
        return;
    }

    // Tags: open tags modal on Enter
    if field_id == Some("tags") && key.code == KeyCode::Enter {
        app.edit.tags_editing = true;
        app.edit.tags_insert_mode = true;
        app.edit.tags_edit_buffer = String::new();
        app.edit.tags_selected_idx = None;
        mark_settings_dirty(app, false);
        return;
    }

    // Yarn RoPE: toggle on Enter
    if field_id == Some("rope_yarn_enabled") && key.code == KeyCode::Enter {
        app.settings.rope_yarn_enabled = !app.settings.rope_yarn_enabled;
        mark_settings_dirty(app, false);
        return;
    }

    // Yarn Params: open modal on Enter
    if field_id == Some("yarn_params") && key.code == KeyCode::Enter {
        app.ui.global_mode = GlobalMode::YarnRoPESettings {
            scale: format!("{:.2}", app.settings.rope_scale),
            freq_base: format!("{:.2}", app.settings.rope_freq_base),
            freq_scale: format!("{:.2}", app.settings.rope_freq_scale),
            selected_field: -1,
            editing: false,
            edit_buffer: String::new(),
            edit_cursor_pos: 0,
        };
        mark_settings_dirty(app, false);
        return;
    }

    // Spec type: open picker on Enter
    if field_id == Some("is_mtp") && key.code == KeyCode::Enter {
        let entries: Vec<ListPickerEntry> = vec![
            "Off".to_string(),
            "draft-mtp".to_string(),
            "draft-simple".to_string(),
            "draft-eagle3".to_string(),
            "ngram-simple".to_string(),
            "ngram-map-k".to_string(),
            "ngram-map-k4v".to_string(),
            "ngram-mod".to_string(),
            "ngram-cache".to_string(),
        ]
        .into_iter()
        .map(|v| ListPickerEntry::with_value(v.clone(), v))
        .collect();
        let spec_type = app.settings.spec_type.clone();
        let selected = entries
            .iter()
            .position(|e| e.value == spec_type)
            .unwrap_or(0);
        app.list_picker = Some(ListPicker {
            kind: ListPickerKind::SpecType,
            entries,
            selected,
            ..Default::default()
        });
        mark_settings_dirty(app, false);
        return;
    }

    // Ctrl+A: set context_length to optimal (computed from available VRAM)
    if field_id == Some("context_length")
        && key.code == KeyCode::Char('a')
        && key.modifiers.contains(KeyModifiers::CONTROL)
    {
        app.compute_optimal_ctx();
        if app.loading.optimal_ctx_size > 0 {
            app.settings.context_length = app.loading.optimal_ctx_size;
            app.add_log(
                format!(
                    "Context set to optimal: {} (fits in available VRAM)",
                    app.loading.optimal_ctx_size
                ),
                crate::config::LogLevel::Info,
            );
        } else {
            app.add_log(
                "Cannot compute optimal context: no model selected or insufficient metadata",
                crate::config::LogLevel::Warning,
            );
        }
        mark_settings_dirty(app, true);
        return;
    }

    // ── Navigation & general edit handlers ──────────────────────────────────

    match key.code {
        KeyCode::Left | KeyCode::Backspace => {
            if !app.settings_state.settings_edit_buffer.is_empty() {
                app.settings_state.settings_edit_buffer.pop();
            } else if let Some(f) = field {
                f.adjust(&mut app.settings, -1, app.loading.model_n_ctx_train);
                if field_id == Some("max_concurrent_predictions") {
                    sync_global_settings(app);
                }
                mark_settings_dirty(app, true);
            } else {
                mark_settings_dirty(app, false);
            }
        }
        KeyCode::Right => {
            if let Some(f) = field {
                f.adjust(&mut app.settings, 1, app.loading.model_n_ctx_train);
            }
            if field_id == Some("max_concurrent_predictions") {
                sync_global_settings(app);
            }
            mark_settings_dirty(app, true);
        }
        KeyCode::Char(c @ '0'..='9') => {
            app.settings_state.settings_edit_buffer.push(c);
        }
        KeyCode::Char('-') => {
            app.settings_state.settings_edit_buffer.push('-');
        }
        KeyCode::Char('.') if !app.settings_state.settings_edit_buffer.contains('.') => {
            app.settings_state.settings_edit_buffer.push('.');
        }
        KeyCode::Enter => {
            if app.settings_state.settings_edit_buffer.is_empty() {
                return;
            }
            if let Some(f) = field {
                f.apply_edit(&mut app.settings, &app.settings_state.settings_edit_buffer);
            }
            if field_id == Some("max_concurrent_predictions") {
                sync_global_settings(app);
            }
            app.settings_state.settings_edit_buffer.clear();
            mark_settings_dirty(app, true);
        }
        KeyCode::Esc if !app.settings_state.settings_edit_buffer.is_empty() => {
            app.settings_state.settings_edit_buffer.clear();
            mark_settings_dirty(app, true);
        }
        _ => {}
    }
}
