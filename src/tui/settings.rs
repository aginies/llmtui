use crate::config::Profile;
use crate::models::{CacheQuantType, GpuLayersMode, LoadMode, ModelSettings, NumMode, SplitMode};
use crate::tui::app::ListPickerEntry;
use crate::tui::colors::*;
use crate::tui::{format_context_k, format_size};
use ratatui::{
    style::{Modifier, Style},
    text::{Line, Span},
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

// ── Function pointer types (zero-cost, no dynamic dispatch) ──────────────────

pub type DisplayFn = fn(&ModelSettings) -> String;
pub type DirtyFn = fn(&ModelSettings, &ModelSettings) -> bool;
pub type AdjustFn = fn(&mut ModelSettings, i32, u32); // u32 = context_limit (0 = no limit)
pub type ApplyEditFn = fn(&mut ModelSettings, &str);
pub type CtrlEToggleFn = fn(&mut ModelSettings);
// ── SettingField ─────────────────────────────────────────────────────────────

pub struct SettingField {
    pub id: &'static str,
    pub name: &'static str,
    pub section: &'static str,
    pub display: DisplayFn,
    pub dirty: DirtyFn,
    pub adjust: AdjustFn,
    pub apply_edit: ApplyEditFn,
    pub ctrl_e_toggle: Option<CtrlEToggleFn>,
    pub is_expert: bool,
    pub is_ultra: bool,
    pub is_enabled: Option<fn(&ModelSettings) -> bool>,
    /// When set, the field is shown even in non-expert mode if the predicate
    /// holds (contextual visibility, e.g. tensor_split when split_mode=Tensor).
    pub show_when: Option<fn(&ModelSettings) -> bool>,
}

impl SettingField {
    pub fn name(&self) -> &str {
        self.name
    }

    pub fn display(&self, settings: &ModelSettings) -> String {
        (self.display)(settings)
    }

    pub fn is_dirty(&self, settings: &ModelSettings, cached: &ModelSettings) -> bool {
        (self.dirty)(settings, cached)
    }

    pub fn adjust(&self, settings: &mut ModelSettings, delta: i32, context_limit: u32) {
        (self.adjust)(settings, delta, context_limit);
    }

    pub fn apply_edit(&self, settings: &mut ModelSettings, buf: &str) {
        (self.apply_edit)(settings, buf);
    }

    pub fn ctrl_e_toggle(&self, settings: &mut ModelSettings) {
        if let Some(toggle) = self.ctrl_e_toggle {
            toggle(settings);
        }
    }

    /// Returns true if this field starts a new section (different from the previous field's section).
    pub fn is_new_section(&self, prev_section: Option<&str>) -> bool {
        Some(self.section) != prev_section
    }
}

// ── Helper constructors (generated from macro) ───────────────────────────────

/// Generate a field constructor function.
/// Variants:
///   - `field` / `expert_field` / `ultra_field` — no ctrl_e_toggle
///   - `field_with_toggle` / `expert_field_with_toggle` / `ultra_field_with_toggle` — with ctrl_e_toggle
macro_rules! make_field_fn {
    ($fn:ident, $expert:expr, $ultra:expr, toggle) => {
        fn $fn(
            id: &'static str,
            name: &'static str,
            section: &'static str,
            display: DisplayFn,
            dirty: DirtyFn,
            adjust: AdjustFn,
            apply_edit: ApplyEditFn,
            ctrl_e_toggle: CtrlEToggleFn,
            _help_text: &'static str,
        ) -> SettingField {
            SettingField {
                id,
                name,
                section,
                display,
                dirty,
                adjust,
                apply_edit,
                ctrl_e_toggle: Some(ctrl_e_toggle),
                is_expert: $expert,
                is_ultra: $ultra,
                is_enabled: None,
                show_when: None,
            }
        }
    };
    ($fn:ident, $expert:expr, $ultra:expr, @none) => {
        fn $fn(
            id: &'static str,
            name: &'static str,
            section: &'static str,
            display: DisplayFn,
            dirty: DirtyFn,
            adjust: AdjustFn,
            apply_edit: ApplyEditFn,
            _help_text: &'static str,
        ) -> SettingField {
            SettingField {
                id,
                name,
                section,
                display,
                dirty,
                adjust,
                apply_edit,
                ctrl_e_toggle: None,
                is_expert: $expert,
                is_ultra: $ultra,
                is_enabled: None,
                show_when: None,
            }
        }
    };
}

make_field_fn!(field, false, false, @none);
make_field_fn!(expert_field, true, false, @none);
make_field_fn!(ultra_field, false, true, @none);
make_field_fn!(field_with_toggle, false, false, toggle);
make_field_fn!(expert_field_with_toggle, true, false, toggle);
make_field_fn!(ultra_field_with_toggle, true, true, toggle);

// ── Shared adjustment and toggle logic ───────────────────────────────────────

fn gpu_layers_adjust(settings: &mut ModelSettings, delta: i32, _context_limit: u32) {
    settings.gpu_layers_mode = match (delta, &settings.gpu_layers_mode) {
        (1, GpuLayersMode::Auto) => GpuLayersMode::Specific(1),
        (1, GpuLayersMode::Specific(n)) => GpuLayersMode::Specific(n + 1),
        (1, GpuLayersMode::All) => GpuLayersMode::Auto,
        (-1, GpuLayersMode::Auto) => GpuLayersMode::Auto,
        (-1, GpuLayersMode::Specific(n)) if *n == 0 => GpuLayersMode::Auto,
        (-1, GpuLayersMode::Specific(n)) if *n == 1 => GpuLayersMode::Specific(0),
        (-1, GpuLayersMode::Specific(n)) => GpuLayersMode::Specific(n - 1),
        (-1, GpuLayersMode::All) => GpuLayersMode::All,
        _ => settings.gpu_layers_mode,
    };
}

fn gpu_layers_apply(settings: &mut ModelSettings, buf: &str) {
    if let Ok(v) = buf.parse::<i32>() {
        settings.gpu_layers_mode = if v < 0 {
            GpuLayersMode::All
        } else {
            GpuLayersMode::Specific(v as u32)
        };
    }
}

fn toggle_flash_attn(settings: &mut ModelSettings) {
    settings.flash_attn = !settings.flash_attn;
}
fn toggle_auto_chat_template(settings: &mut ModelSettings) {
    settings.auto_chat_template = !settings.auto_chat_template;
}

fn toggle_fit(settings: &mut ModelSettings) {
    settings.fit = !settings.fit;
}
fn toggle_kv_cache_offload(settings: &mut ModelSettings) {
    settings.kv_cache_offload = !settings.kv_cache_offload;
}
fn toggle_uniform_cache(settings: &mut ModelSettings) {
    settings.uniform_cache = !settings.uniform_cache;
}
fn toggle_swa_full(settings: &mut ModelSettings) {
    settings.swa_full = !settings.swa_full;
}
fn toggle_mtp(settings: &mut ModelSettings) {
    if settings.spec_type.is_empty() {
        settings.spec_type = "draft-mtp".to_string();
    } else {
        settings.spec_type = String::new();
    }
}

fn toggle_rope_yarn_enabled(settings: &mut ModelSettings) {
    settings.rope_yarn_enabled = !settings.rope_yarn_enabled;
}
fn toggle_ignore_eos(settings: &mut ModelSettings) {
    settings.ignore_eos = !settings.ignore_eos;
}
fn toggle_max_tokens(settings: &mut ModelSettings) {
    settings.max_tokens = settings.max_tokens.map_or(Some(2048), |_| None);
}
fn toggle_max_concurrent_predictions(settings: &mut ModelSettings) {
    settings.max_concurrent_predictions = settings
        .max_concurrent_predictions
        .map_or(Some(1), |_| None);
}
fn toggle_cache_type_k(settings: &mut ModelSettings) {
    settings.cache_type_k = settings
        .cache_type_k
        .map_or(Some(CacheQuantType::F16), |_| None);
}
fn toggle_cache_type_v(settings: &mut ModelSettings) {
    settings.cache_type_v = settings
        .cache_type_v
        .map_or(Some(CacheQuantType::F16), |_| None);
}
fn clear_tensor_split(settings: &mut ModelSettings) {
    settings.tensor_split.clear();
}
fn clear_mmproj(settings: &mut ModelSettings) {
    settings.mmproj = None;
}

/// Display for the `mmproj` field: the file name when set, "None" otherwise.
fn format_mmproj_display(s: &ModelSettings) -> String {
    match s.mmproj.as_ref() {
        Some(p) => p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| p.to_string_lossy().to_string()),
        None => crate::t!("dialog.mmproj.none").to_string(),
    }
}
fn toggle_expert_count(settings: &mut ModelSettings) {
    settings.expert_count = match settings.expert_count {
        0 => 1,
        -1 => 0,
        _ => -1,
    };
}

fn format_devices_display(s: &ModelSettings) -> String {
    if s.devices.is_empty() {
        crate::t!("dialog.gpu_devices.all").to_string()
    } else {
        s.devices.join(", ")
    }
}
fn toggle_presence_penalty(settings: &mut ModelSettings) {
    settings.presence_penalty = settings.presence_penalty.map_or(Some(0.0), |_| None);
}
fn toggle_frequency_penalty(settings: &mut ModelSettings) {
    settings.frequency_penalty = settings.frequency_penalty.map_or(Some(0.0), |_| None);
}

// ── Diff macros for profile settings comparison ──────────────────────────────

macro_rules! diff_int {
    ($parts:expr, $s:expr, $c:expr, $field:ident, $label:literal) => {
        if let Some(v) = $s.$field
            && v != $c.$field
        {
            $parts.push(format!("{}={}", $label, v));
        }
    };
}
macro_rules! diff_float {
    ($parts:expr, $s:expr, $c:expr, $field:ident, $label:literal) => {
        if let Some(v) = $s.$field
            && (v - $c.$field).abs() > 0.001
        {
            $parts.push(format!("{}={:.2}", $label, v));
        }
    };
}
macro_rules! diff_string {
    ($parts:expr, $s:expr, $c:expr, $field:ident, $label:literal) => {
        if let Some(v) = &$s.$field
            && v != &$c.$field
        {
            $parts.push(format!("{}={}", $label, v));
        }
    };
}
macro_rules! diff_enum {
    ($parts:expr, $s:expr, $c:expr, $field:ident, $label:literal) => {
        if let Some(ref v) = $s.$field
            && *v != $c.$field
        {
            $parts.push(format!("{}={}", $label, v));
        }
    };
}
macro_rules! diff_option {
    ($parts:expr, $s:expr, $c:expr, $field:ident, $label:literal) => {
        if $s.$field != $c.$field {
            if let Some(ref v) = $s.$field {
                $parts.push(format!("{}={}", $label, v));
            }
        }
    };
}
macro_rules! diff_option_float {
    ($parts:expr, $s:expr, $c:expr, $field:ident, $label:literal) => {
        if let Some(v) = $s.$field {
            let current_val = $c.$field.unwrap_or(0.0);
            if (v - current_val).abs() > 0.001 {
                $parts.push(format!("{}={:.2}", $label, v));
            }
        }
    };
}

// ── All Fields (Interleaved for context-aware expert mode) ────────────────────

pub fn all_fields() -> Vec<SettingField> {
    vec![
        // ── Loading ───────────────────────────────────────────────────────────
        field(
            "system_prompt_preset_name",
            "Prompt",
            "Loading",
            |s| s.system_prompt_preset_name.clone(),
            |s, c| s.system_prompt_preset_name != c.system_prompt_preset_name,
            |_, _, _| {},
            |_, _| {},
            "System prompt preset. Pre-configured prompts that shape how the model behaves (e.g., 'coder', 'assistant', 'creative'). Affects the model's personality and output style.",
        ),
        field(
            "context_length",
            "Context",
            "Loading",
            |s| format_context_k(s.context_length, s.rope_yarn_enabled, s.rope_scale),
            |s, c| s.context_length != c.context_length,
            |s, delta, ctx_limit| {
                let mut val = (s.context_length as i32 + delta * 128).max(128) as u32;
                if ctx_limit > 0 {
                    val = val.min(ctx_limit);
                }
                s.context_length = val;
            },
            |s, buf| {
                if let Ok(v) = buf.parse::<u32>() {
                    s.context_length = v.max(128);
                }
            },
            "Context window size in tokens. Determines how much of the conversation history is kept in memory. A larger context allows longer conversations but uses more RAM. Typical: 32k-256k depending on model and RAM.",
        ),
        field_with_toggle(
            "cont_batching",
            "Cont Batching",
            "Loading",
            |s| s.cont_batching.to_string(),
            |s, c| s.cont_batching != c.cont_batching,
            |_, _, _| {},
            |_, _| {},
            |s| s.cont_batching = !s.cont_batching,
            "Enable continuous batching (--cont-batching). Allows llama-server to batch tokens from multiple concurrent requests together, improving throughput under parallel load. Toggle on/off with Enter.",
        ),
        expert_field_with_toggle(
            "rope_yarn_enabled",
            "Yarn RoPE",
            "Loading",
            |s| s.rope_yarn_enabled.to_string(),
            |s, c| s.rope_yarn_enabled != c.rope_yarn_enabled,
            |_, _, _| {},
            |_, _| {},
            toggle_rope_yarn_enabled,
            "Enable YaRN (Yet another RoPE extensioN) for scaling context beyond training limits. YaRN uses a frequency rescaling technique to handle longer contexts. Toggle on/off with Enter.",
        ),
        {
            let mut f = expert_field(
                "yarn_params",
                "Yarn Params",
                "Loading",
                |s| {
                    format!(
                        "scale={:.2} base={:.2} scale_f={:.2}",
                        s.rope_scale, s.rope_freq_base, s.rope_freq_scale
                    )
                },
                |s, c| {
                    s.rope_scale != c.rope_scale
                        || s.rope_freq_base != c.rope_freq_base
                        || s.rope_freq_scale != c.rope_freq_scale
                },
                |_, _, _| {},
                |_, _| {},
                "YaRN configuration: rope_scale (context multiplier), rope_freq_base (frequency base), rope_freq_scale (frequency scaling). Press Enter to open the YaRN parameter editor.",
            );
            f.is_enabled = Some(|s| s.rope_yarn_enabled);
            f
        },
        expert_field(
            "keep",
            "Keep",
            "Loading",
            |s| s.keep.to_string(),
            |s, c| s.keep != c.keep,
            |s, delta, _| {
                s.keep = (s.keep + delta).max(0);
            },
            |s, buf| {
                if let Ok(v) = buf.parse::<i32>() {
                    s.keep = v;
                }
            },
            "Number of layers to keep in memory when swapping (negative = all). Useful for fast reloading of the same model. Typical: -1 (all) or 0 (none).",
        ),
        expert_field_with_toggle(
            "chat_template",
            "Chat Template",
            "Loading",
            |s| {
                if s.auto_chat_template {
                    "Auto (detect)".to_string()
                } else if let Some(ref t) = s.chat_template {
                    if t.ends_with(".jinja") {
                        let filename = std::path::Path::new(t)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or(t);
                        filename.to_string()
                    } else {
                        t.clone()
                    }
                } else {
                    "None".to_string()
                }
            },
            |s, c| {
                s.auto_chat_template != c.auto_chat_template || s.chat_template != c.chat_template
            },
            |_, _, _| {},
            |_, _| {},
            toggle_auto_chat_template,
            "Select chat template: Auto (detect) uses GGUF architecture metadata, specific template names use llama.cpp built-in templates, Select a Template file picks a .jinja file from any directory, None disables template. Press Enter to open picker.",
        ),
        {
            let mut f = expert_field(
                "mmproj",
                "MMProj",
                "Loading",
                format_mmproj_display,
                |s, c| s.mmproj != c.mmproj,
                |_, _, _| {},
                |s, buf| {
                    let t = buf.trim();
                    s.mmproj = if t.is_empty() {
                        None
                    } else {
                        Some(std::path::PathBuf::from(t))
                    };
                },
                "Multimodal projector file (--mmproj), required by vision models. Press Enter to open the picker (discovered projectors + manual entry). Ctrl+E clears the value.",
            );
            f.ctrl_e_toggle = Some(clear_mmproj);
            f
        },
        expert_field(
            "load_mode",
            "Load Mode",
            "Loading",
            |s| s.load_mode.to_string(),
            |s, c| s.load_mode != c.load_mode,
            |s, delta, _| {
                let mut val = s.load_mode;
                val = match (delta, val) {
                    (1, LoadMode::None) => LoadMode::Mmap,
                    (1, LoadMode::Mmap) => LoadMode::Mlock,
                    (1, LoadMode::Mlock) => LoadMode::MmapMlock,
                    (1, LoadMode::MmapMlock) => LoadMode::Dio,
                    (1, LoadMode::Dio) => LoadMode::None,
                    (-1, LoadMode::None) => LoadMode::Dio,
                    (-1, LoadMode::Mmap) => LoadMode::None,
                    (-1, LoadMode::Mlock) => LoadMode::Mmap,
                    (-1, LoadMode::MmapMlock) => LoadMode::Mlock,
                    (-1, LoadMode::Dio) => LoadMode::MmapMlock,
                    _ => val,
                };
                s.load_mode = val;
            },
            |_, _| {},
            "Model file load mode (--load-mode): None (default), Mmap, Mlock, Mmap+Mlock, or Dio. Mmap memory-maps the model file. Mlock keeps it in RAM (no swap). Dio uses DirectIO if available.",
        ),
        expert_field(
            "numa",
            "NUMA",
            "Loading",
            |s| s.numa.to_string(),
            |s, c| s.numa != c.numa,
            |s, delta, _| {
                let mut val = s.numa;
                val = match (delta, val) {
                    (1, NumMode::None) => NumMode::Distribute,
                    (1, NumMode::Distribute) => NumMode::Isolate,
                    (1, NumMode::Isolate) => NumMode::Numactl,
                    (1, NumMode::Numactl) => NumMode::None,
                    (-1, NumMode::None) => NumMode::Numactl,
                    (-1, NumMode::Distribute) => NumMode::None,
                    (-1, NumMode::Isolate) => NumMode::Distribute,
                    (-1, NumMode::Numactl) => NumMode::Isolate,
                    _ => val,
                };
                s.numa = val;
            },
            |_, _| {},
            "NUMA (Non-Uniform Memory Access) strategy: None, Distribute, Isolate, or Numactl. Affects CPU thread affinity on multi-socket systems. None = default.",
        ),
        // ── GPU Offload ───────────────────────────────────────────────────────
        field(
            "gpu_layers_mode",
            "GPU Layers",
            "GPU Offload",
            |s| match s.gpu_layers_mode {
                GpuLayersMode::Auto => "Auto".to_string(),
                GpuLayersMode::Specific(n) => n.to_string(),
                GpuLayersMode::All => "All".to_string(),
            },
            |s, c| s.gpu_layers_mode != c.gpu_layers_mode,
            gpu_layers_adjust,
            gpu_layers_apply,
            "How many model layers to offload to GPU. Arrow keys cycle: Auto → 1 → 2 → ... → N → All → Auto. Auto lets llama.cpp decide based on VRAM. All loads every layer (999). Specific number sets exact offload count.",
        ),
        expert_field(
            "split_mode",
            "Split Mode",
            "GPU Offload",
            |s| s.split_mode.to_string(),
            |s, c| s.split_mode != c.split_mode,
            |s, delta, _| {
                let mut val = s.split_mode;
                val = match (delta, val) {
                    (1, SplitMode::None) => SplitMode::Layer,
                    (1, SplitMode::Layer) => SplitMode::Row,
                    (1, SplitMode::Row) => SplitMode::Tensor,
                    (1, SplitMode::Tensor) => SplitMode::None,
                    (-1, SplitMode::None) => SplitMode::Tensor,
                    (-1, SplitMode::Layer) => SplitMode::None,
                    (-1, SplitMode::Row) => SplitMode::Layer,
                    (-1, SplitMode::Tensor) => SplitMode::Row,
                    _ => val,
                };
                s.split_mode = val;
                // Switching to Tensor: default the split to each GPU's VRAM
                // (e.g. "24,16") so it is visible and persisted on save.
                if val == SplitMode::Tensor && s.tensor_split.is_empty() {
                    s.tensor_split = crate::backend::hardware::default_tensor_split(s.backend)
                        .unwrap_or_default();
                }
            },
            |_, _| {},
            "GPU split strategy: None, Layer (default), Row, or Tensor. Controls how model layers are distributed across multiple GPUs. Layer splits by layer count, Row/Tensor split by matrix dimensions for multi-GPU setups.",
        ),
        {
            let mut f = expert_field(
                "tensor_split",
                "Tensor Split",
                "GPU Offload",
                |s| s.tensor_split.clone(),
                |s, c| s.tensor_split != c.tensor_split,
                |_s, delta, _| {
                    let _ = delta;
                },
                |s, buf| {
                    s.tensor_split = buf.to_string();
                },
                "Fraction of model weights to load on each GPU (comma-separated for multi-GPU, e.g. '24,16'). Press Enter to open the picker (auto / equal / manual). Ctrl+E clears the value (back to auto).",
            );
            f.show_when = Some(|s| s.split_mode == SplitMode::Tensor);
            f.ctrl_e_toggle = Some(clear_tensor_split);
            f
        },
        expert_field(
            "devices",
            "GPU Devices",
            "GPU Offload",
            format_devices_display,
            |s, c| s.devices != c.devices,
            |_, _, _| {},
            |_, _| {},
            "GPU device names to restrict offloading to (from llama-server --list-devices). Empty = use all detected devices. Press Enter to open the multi-select picker. (documentation only; UI help comes from field.help.devices)",
        ),
        field_with_toggle(
            "fit",
            "Fit",
            "GPU Offload",
            |s| s.fit.to_string(),
            |s, c| s.fit != c.fit,
            |_, _, _| {},
            |_, _| {},
            toggle_fit,
            "Automatically adjust arguments to fit device memory. Toggle on/off with Enter.",
        ),
        field_with_toggle(
            "flash_attn",
            "Flash Attention",
            "GPU Offload",
            |s| s.flash_attn.to_string(),
            |s, c| s.flash_attn != c.flash_attn,
            |_, _, _| {},
            |_, _| {},
            toggle_flash_attn,
            "Enable Flash Attention (flash-attn) for faster inference. Requires compatible GPU (Ampere+ / Ada). Significantly speeds up long-context inference. Only works with certain GGUF formats.",
        ),
        field_with_toggle(
            "kv_cache_offload",
            "KV Cache Offload",
            "GPU Offload",
            |s| s.kv_cache_offload.to_string(),
            |s, c| s.kv_cache_offload != c.kv_cache_offload,
            |_, _, _| {},
            |_, _| {},
            toggle_kv_cache_offload,
            "Offload KV cache to RAM when GPU memory is full. Allows larger batch sizes and contexts at the cost of some speed. Useful when VRAM is limited but you still want longer conversations.",
        ),
        // ── Cache type fields ──────────────────────────────────────────────────
        {
            let mut f = expert_field(
                "cache_type_k",
                "Cache Type K",
                "GPU Offload",
                |s| {
                    s.cache_type_k
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "Disabled".to_string())
                },
                |s, c| s.cache_type_k != c.cache_type_k,
                |s, delta, _| {
                    let mut val = s.cache_type_k.unwrap_or(CacheQuantType::F16);
                    let turbo = s.is_turboquant_backend();
                    val = if delta > 0 {
                        val.next_with_turbo(turbo)
                    } else {
                        val.prev_with_turbo(turbo)
                    };
                    s.cache_type_k = Some(val);
                },
                |s, buf| {
                    if let Ok(n) = buf.parse::<u8>() {
                        s.cache_type_k = Some(CacheQuantType::from_u8(n));
                    }
                },
                "Quantization precision for KV cache keys. Lower precision (e.g., Q4, Q8) saves VRAM but may slightly reduce quality. Default is usually FP16. Use lower values if running out of VRAM.",
            );
            f.ctrl_e_toggle = Some(toggle_cache_type_k);
            f
        },
        {
            let mut f = expert_field(
                "cache_type_v",
                "Cache Type V",
                "GPU Offload",
                |s| {
                    s.cache_type_v
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "Disabled".to_string())
                },
                |s, c| s.cache_type_v != c.cache_type_v,
                |s, delta, _| {
                    let mut val = s.cache_type_v.unwrap_or(CacheQuantType::F16);
                    let turbo = s.is_turboquant_backend();
                    val = if delta > 0 {
                        val.next_with_turbo(turbo)
                    } else {
                        val.prev_with_turbo(turbo)
                    };
                    s.cache_type_v = Some(val);
                },
                |s, buf| {
                    if let Ok(n) = buf.parse::<u8>() {
                        s.cache_type_v = Some(CacheQuantType::from_u8(n));
                    }
                },
                "Quantization precision for KV cache values. Lower precision (e.g., Q4, Q8) saves VRAM but may slightly reduce quality. Default is usually FP16. Use lower values if running out of VRAM.",
            );
            f.ctrl_e_toggle = Some(toggle_cache_type_v);
            f
        },
        expert_field_with_toggle(
            "expert_count",
            "Active Experts",
            "GPU Offload",
            |s| {
                if s.expert_count > 0 {
                    s.expert_count.to_string()
                } else if s.expert_count == -1 {
                    "Auto".to_string()
                } else {
                    "Disabled".to_string()
                }
            },
            |s, c| s.expert_count != c.expert_count,
            |s, delta, _| {
                s.expert_count = (s.expert_count + delta).clamp(-1, 99);
            },
            |s, buf| {
                if let Ok(v) = buf.parse::<i32>() {
                    s.expert_count = v.clamp(-1, 99);
                }
            },
            toggle_expert_count,
            "Number of MoE (Mixture of Experts) experts to activate per token. -1 = auto (all active). Reducing this speeds up inference for MoE models like Mixtral but may reduce quality. Typical: 2-8 for Mixtral.",
        ),
        // ── Evaluation ────────────────────────────────────────────────────────
        field(
            "batch_size",
            "Eval Batch",
            "Evaluation",
            |s| s.batch_size.to_string(),
            |s, c| s.batch_size != c.batch_size,
            |s, delta, _| {
                s.batch_size = (s.batch_size as i32 + delta * 64).max(1) as u32;
            },
            |s, buf| {
                if let Ok(v) = buf.parse::<u32>() {
                    s.batch_size = v.max(1);
                }
            },
            "Batch size for evaluation (inference). Larger batches use more VRAM but can improve throughput via parallelism. Small values (1-8) for low VRAM, larger (16-128) for high VRAM setups.",
        ),
        field(
            "ubatch_size",
            "Ubatch Size",
            "Evaluation",
            |s| s.ubatch_size.to_string(),
            |s, c| s.ubatch_size != c.ubatch_size,
            |s, delta, _| {
                s.ubatch_size = (s.ubatch_size as i32 + delta * 64).max(1) as u32;
            },
            |s, buf| {
                if let Ok(v) = buf.parse::<u32>() {
                    s.ubatch_size = v.max(1);
                }
            },
            "Physical maximum batch size (micro-batch): the actual chunk computed at once. This is the VRAM-driven limit and must be <= Eval Batch (higher values are clamped automatically). Lower it if the server fails to start with out-of-memory errors.",
        ),
        field_with_toggle(
            "uniform_cache",
            "Unified KV",
            "Evaluation",
            |s| s.uniform_cache.to_string(),
            |s, c| s.uniform_cache != c.uniform_cache,
            |_, _, _| {},
            |_, _| {},
            toggle_uniform_cache,
            "Share KV cache across sequences. Reduces VRAM usage when running multiple requests by reusing allocated cache. May slightly reduce performance but enables more concurrent users.",
        ),
        expert_field(
            "cache_reuse",
            "Cache Reuse",
            "Evaluation",
            |s| s.cache_reuse.to_string(),
            |s, c| s.cache_reuse != c.cache_reuse,
            |s, delta, _| {
                s.cache_reuse = (s.cache_reuse as i32 + delta * 16).max(0) as u32;
            },
            |s, buf| {
                if let Ok(v) = buf.parse::<u32>() {
                    s.cache_reuse = v;
                }
            },
            "Minimum chunk size (in tokens) before KV cache is reused across requests. Higher values (e.g., 128, 256) only cache large shared prefixes, reducing disk write churn. Lower values (0-32) cache more aggressively. Adjust with Left/Right arrows (step 16).",
        ),
        expert_field_with_toggle(
            "swa_full",
            "SWA Full Cache",
            "Evaluation",
            |s| s.swa_full.to_string(),
            |s, c| s.swa_full != c.swa_full,
            |_, _, _| {},
            |_, _| {},
            toggle_swa_full,
            "Enable full-size sliding window attention cache. Stores complete KV entries for SWA layers instead of compressed representation. Uses more VRAM but preserves quality on very long contexts. Toggle with Enter.",
        ),
        expert_field_with_toggle(
            "max_concurrent_predictions",
            "Max Concurrent Pred",
            "Evaluation",
            |s| {
                s.max_concurrent_predictions
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "Off".to_string())
            },
            |s, c| s.max_concurrent_predictions != c.max_concurrent_predictions,
            |s, delta, _| match s.max_concurrent_predictions {
                Some(n) => {
                    s.max_concurrent_predictions = Some(((n as i32) + delta).clamp(1, 10) as u32)
                }
                None => s.max_concurrent_predictions = Some(1),
            },
            |s, buf| {
                if let Ok(v) = buf.parse::<u32>() {
                    s.max_concurrent_predictions = Some(v.clamp(1, 10));
                }
            },
            toggle_max_concurrent_predictions,
            "Maximum number of models that can run simultaneously. Press Enter to open a picker that shows how context length divides per model. Each model needs its own VRAM/CPU resources.",
        ),
        // ── Sampling ──────────────────────────────────────────────────────────
        field(
            "seed",
            "Seed",
            "Sampling",
            |s| s.seed.to_string(),
            |s, c| s.seed != c.seed,
            |s, delta, _| {
                s.seed = (s.seed + delta).max(-1);
            },
            |s, buf| {
                if let Ok(v) = buf.parse::<i32>() {
                    s.seed = v;
                }
            },
            "Random seed for reproducible outputs. -1 = random (default). Set to a fixed value for deterministic, repeatable responses — useful for debugging or testing prompts.",
        ),
        field(
            "temperature",
            "Temp",
            "Sampling",
            |s| format!("{:.2}", s.temperature),
            |s, c| (s.temperature - c.temperature).abs() > 0.001,
            |s, delta, _| {
                s.temperature =
                    ((s.temperature * 100.0 + delta as f32 * 5.0) / 100.0).clamp(0.0, 2.0);
            },
            |s, buf| {
                if let Ok(v) = buf.parse::<f32>() {
                    s.temperature = v.clamp(0.0, 2.0);
                }
            },
            "Sampling temperature. Controls creativity: 0 = deterministic (most predictable), 0.7 = balanced, 1.0+ = creative. Lower values produce more focused, factual outputs. Typical: 0.7-0.9 for general use.",
        ),
        field(
            "top_k",
            "Top-k",
            "Sampling",
            |s| s.top_k.to_string(),
            |s, c| s.top_k != c.top_k,
            |s, delta, _| {
                s.top_k = (s.top_k + delta).max(1);
            },
            |s, buf| {
                if let Ok(v) = buf.parse::<i32>() {
                    s.top_k = v.max(0);
                }
            },
            "Only consider the top k most likely tokens at each step. Smaller top-k (e.g., 10-40) makes output more deterministic. Larger values allow more variety. Typical: 40-50. Set to 0 to disable.",
        ),
        field(
            "top_p",
            "Top-p",
            "Sampling",
            |s| format!("{:.2}", s.top_p),
            |s, c| (s.top_p - c.top_p).abs() > 0.001,
            |s, delta, _| {
                s.top_p = ((s.top_p * 100.0 + delta as f32 * 5.0) / 100.0).clamp(0.0, 1.0);
            },
            |s, buf| {
                if let Ok(v) = buf.parse::<f32>() {
                    s.top_p = v.clamp(0.0, 1.0);
                }
            },
            "Nucleus sampling: only consider tokens whose cumulative probability reaches p. Smaller top-p (e.g., 0.9) is more conservative, larger (e.g., 0.95-0.99) allows more variety. Often preferred over top-k. Typical: 0.9-0.95.",
        ),
        field(
            "min_p",
            "Min P",
            "Sampling",
            |s| format!("{:.2}", s.min_p),
            |s, c| (s.min_p - c.min_p).abs() > 0.001,
            |s, delta, _| {
                s.min_p = ((s.min_p * 100.0 + delta as f32 * 5.0) / 100.0).clamp(0.0, 1.0);
            },
            |s, buf| {
                if let Ok(v) = buf.parse::<f32>() {
                    s.min_p = v.clamp(0.0, 1.0);
                }
            },
            "Minimum probability threshold relative to the most likely token. Tokens below min_p * max_prob are excluded. A filter that's more principled than top-k/top-p for controlling diversity. Typical: 0.01-0.1.",
        ),
        ultra_field(
            "typical_p",
            "Typical P",
            "Sampling",
            |s| format!("{:.2}", s.typical_p),
            |s, c| (s.typical_p - c.typical_p).abs() > 0.001,
            |s, delta, _| {
                s.typical_p = ((s.typical_p * 100.0 + delta as f32 * 5.0) / 100.0).clamp(0.0, 1.0);
            },
            |s, buf| {
                if let Ok(v) = buf.parse::<f32>() {
                    s.typical_p = v.clamp(0.0, 1.0);
                }
            },
            "Locally typical sampling (typ_p). Controls diversity by keeping tokens with typical probability mass. Values near 1.0 = no effect, 0.1-0.5 = moderate diversity. Typical: 1.0 (off).",
        ),
        ultra_field_with_toggle(
            "ignore_eos",
            "Ignore EOS",
            "Sampling",
            |s| s.ignore_eos.to_string(),
            |s, c| s.ignore_eos != c.ignore_eos,
            |_, _, _| {},
            |_, _| {},
            toggle_ignore_eos,
            "Ignore end-of-sequence tokens during generation. Toggle on/off with Enter. Useful when you want to force the model to continue generating.",
        ),
        field_with_toggle(
            "max_tokens",
            "Max Tokens",
            "Sampling",
            |s| {
                s.max_tokens
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "Disabled".to_string())
            },
            |s, c| s.max_tokens != c.max_tokens,
            |s, delta, _| {
                let current = s.max_tokens.unwrap_or(0);
                s.max_tokens = Some((current as i32 + delta * 16).max(16) as u32);
            },
            |s, buf| {
                if let Ok(v) = buf.parse::<i32>() {
                    s.max_tokens = if v == 0 { None } else { Some(v as u32) };
                }
            },
            toggle_max_tokens,
            "Maximum number of tokens to generate in the response. Prevents runaway responses. Set to 0 or Disabled for no limit. Typical: 4096-8192 for chat, higher for code generation.",
        ),
        // ── Repetition ────────────────────────────────────────────────────────
        field(
            "repeat_penalty",
            "Repeat Penalty",
            "Repetition",
            |s| format!("{:.2}", s.repeat_penalty),
            |s, c| (s.repeat_penalty - c.repeat_penalty).abs() > 0.001,
            |s, delta, _| {
                s.repeat_penalty =
                    ((s.repeat_penalty * 100.0 + delta as f32 * 5.0) / 100.0).clamp(1.0, 2.0);
            },
            |s, buf| {
                if let Ok(v) = buf.parse::<f32>() {
                    s.repeat_penalty = v.clamp(0.0, 2.0);
                }
            },
            "Controls repetition penalty (1.0 = no penalty, 1.1 = mild, 1.2 = strong). Higher values discourage the model from repeating phrases. Typical: 1.05-1.15 for most use cases.",
        ),
        field(
            "repeat_last_n",
            "Repeat Last N",
            "Repetition",
            |s| s.repeat_last_n.to_string(),
            |s, c| s.repeat_last_n != c.repeat_last_n,
            |s, delta, _| {
                s.repeat_last_n = (s.repeat_last_n + delta).max(0);
            },
            |s, buf| {
                if let Ok(v) = buf.parse::<i32>() {
                    s.repeat_last_n = v.max(0);
                }
            },
            "How many recent tokens to check for repetition (0 = all). Smaller values (32-64) focus on local repetition, larger values (128-256) catch longer patterns. Typical: 64.",
        ),
        expert_field_with_toggle(
            "presence_penalty",
            "Presence Penalty",
            "Repetition",
            |s| {
                s.presence_penalty
                    .map(|v| {
                        if (v - 0.0).abs() < 0.001 {
                            "Off".to_string()
                        } else {
                            format!("{:.2}", v)
                        }
                    })
                    .unwrap_or_else(|| "Off".to_string())
            },
            |s, c| match (s.presence_penalty, c.presence_penalty) {
                (Some(v1), Some(v2)) => (v1 - v2).abs() > 0.001,
                (None, None) => false,
                _ => true,
            },
            |s, delta, _| {
                let current = s.presence_penalty.unwrap_or(0.0);
                s.presence_penalty =
                    Some(((current * 100.0 + delta as f32 * 5.0) / 100.0).clamp(-2.0, 2.0));
            },
            |s, buf| {
                if let Ok(v) = buf.parse::<f32>() {
                    s.presence_penalty = Some(v.clamp(-2.0, 2.0));
                }
            },
            toggle_presence_penalty,
            "Encourages the model to talk about new topics (+) or stay on topic (-). Positive values reduce topic repetition, negative values encourage deeper exploration. Typical: 0.0 (off).",
        ),
        expert_field_with_toggle(
            "frequency_penalty",
            "Freq Penalty",
            "Repetition",
            |s| {
                s.frequency_penalty
                    .map(|v| {
                        if (v - 0.0).abs() < 0.001 {
                            "Off".to_string()
                        } else {
                            format!("{:.2}", v)
                        }
                    })
                    .unwrap_or_else(|| "Off".to_string())
            },
            |s, c| match (s.frequency_penalty, c.frequency_penalty) {
                (Some(v1), Some(v2)) => (v1 - v2).abs() > 0.001,
                (None, None) => false,
                _ => true,
            },
            |s, delta, _| {
                let current = s.frequency_penalty.unwrap_or(0.0);
                s.frequency_penalty =
                    Some(((current * 100.0 + delta as f32 * 5.0) / 100.0).clamp(-2.0, 2.0));
            },
            |s, buf| {
                if let Ok(v) = buf.parse::<f32>() {
                    s.frequency_penalty = Some(v.clamp(-2.0, 2.0));
                }
            },
            toggle_frequency_penalty,
            "Penalizes tokens based on how often they appear in the text (+) or rewards them (-). Positive values reduce word repetition, negative values encourage denser language. Typical: 0.0 (off).",
        ),
        // ── DRY ───────────────────────────────────────────────────────────────
        // ── Speculative Decoding ─────────────────────────────────────────────
        expert_field_with_toggle(
            "is_mtp",
            "MTP",
            "Speculative",
            |s| {
                if s.spec_type.is_empty() {
                    "Off".to_string()
                } else {
                    s.spec_type.clone()
                }
            },
            |s, c| s.spec_type != c.spec_type,
            |_, _, _| {},
            |_, _| {},
            toggle_mtp,
            "Speculative decoding method for faster inference. Options: Off, draft-mtp (MTP-based), draft-simple, draft-eagle3, ngram-simple, ngram-map-k, ngram-map-k4v, ngram-mod, ngram-cache. Draft-mtp requires a compatible model with MTP architecture.",
        ),
        expert_field(
            "draft_tokens",
            "Spec Draft N Max",
            "Speculative",
            |s| s.draft_tokens.to_string(),
            |s, c| s.draft_tokens != c.draft_tokens,
            |s, delta, _| {
                s.draft_tokens = (s.draft_tokens as i32 + delta).clamp(0, 16) as u32;
            },
            |s, buf| {
                if let Ok(v) = buf.parse::<u32>() {
                    s.draft_tokens = v.min(16);
                }
            },
            "Maximum number of draft tokens per step (0-16). More drafts = more potential speedup but also more wasted computation if drafts are rejected. Typical: 4-8 for draft-mtp.",
        ),
        // ── Tags ──────────────────────────────────────────────────────────────
        field(
            "tags",
            "Tags (Enter to edit)",
            "Tags",
            |s| {
                if s.tags.is_empty() {
                    "None".to_string()
                } else {
                    s.tags.join(", ")
                }
            },
            |s, c| s.tags != c.tags,
            |_, _, _| {},
            |_, _| {},
            "Comma-separated labels for the model (e.g., 'coding, chat, reasoning'). Used for filtering and organization. Press Enter to open a tag editor.",
        ),
        // ── Backend ───────────────────────────────────────────────────────────
        field(
            "backend_version",
            "LLama.cpp Version",
            "Backend",
            |s| s.get_active_backend_version_display().to_string(),
            |s, c| s.get_active_backend_version() != c.get_active_backend_version(),
            |_, _, _| {},
            |_, _| {},
            "Select the llama.cpp backend binary (CPU / Vulkan / ROCm / CUDA). Press Enter to open a version picker. Different backends support different GPU types and features.",
        ),
        ultra_field_with_toggle(
            "webui",
            "WebUI",
            "Server",
            |s| s.webui.to_string(),
            |s, c| s.webui != c.webui,
            |_, _, _| {},
            |_, _| {},
            |s| s.webui = !s.webui,
            "Toggle the llama.cpp built-in web UI. When enabled, the server serves its web interface. When disabled, only the API endpoints are available with no web interface.",
        ),
        ultra_field_with_toggle(
            "cache_prompt",
            "Cache Prompt",
            "Server",
            |s| s.cache_prompt.to_string(),
            |s, c| s.cache_prompt != c.cache_prompt,
            |_, _, _| {},
            |_, _| {},
            |s| s.cache_prompt = !s.cache_prompt,
            "Enable caching of the prompt (conversation history). When enabled, the prompt is cached to disk for faster reloading. When disabled, the full prompt is sent each time.",
        ),
    ]
}

pub fn filtered_fields(expert_mode: bool, settings: &ModelSettings) -> Vec<SettingField> {
    all_fields()
        .into_iter()
        .filter(|f| {
            let base = if expert_mode {
                !f.is_ultra // In expert mode, hide ultra experts
            } else {
                !f.is_expert
            };
            // Contextual fields (show_when) appear in non-expert mode when
            // their predicate holds, regardless of the expert flag.
            base || f.show_when.is_some_and(|w| w(settings))
        })
        .collect()
}

/// Build the tensor-split picker entries from detected per-GPU VRAM (GiB)
/// and the currently configured value.
///
/// Returns `(label, value)` pairs:
/// - "Auto (VRAM)" — proportional to each GPU's VRAM (only with ≥2 GPUs)
/// - "Equal weights" — one `1` per GPU (min 2)
/// - "Manual entry" — carries the current value into the edit buffer
pub fn tensor_split_entries(vram_gib: &[u32], current: &str) -> Vec<(String, String)> {
    let mut entries: Vec<(String, String)> = Vec::new();
    if let Some(auto) = crate::backend::hardware::tensor_split_from_vram(vram_gib) {
        entries.push((crate::t_fmt!("dialog.tensor_split.auto", auto), auto));
    }
    let n = vram_gib.len().max(2);
    let equal = vec!["1"; n].join(",");
    entries.push((crate::t_fmt!("dialog.tensor_split.equal", equal), equal));
    entries.push((
        crate::t!("dialog.tensor_split.manual").to_string(),
        current.to_string(),
    ));
    entries
}

/// Validate a tensor-split value: comma/colon-separated non-negative numbers
/// (e.g. `24,16` or `0.5:0.5`). Empty is valid (server picks the default).
pub fn is_valid_tensor_split(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() {
        return true;
    }
    t.split([',', ':'])
        .map(|p| p.trim())
        .all(|p| p.parse::<f64>().is_ok_and(|v| v >= 0.0))
}

// ── MMProj (multimodal projector) picker ─────────────────────────────────

/// Sentinel value of the MMProj picker's "No offload" checkbox row. Selecting it
/// toggles `ModelSettings::mmproj_no_offload` instead of committing a projector.
pub const MMPROJ_NO_OFFLOAD_VALUE: &str = "__no_mmproj_offload__";

/// Build the mmproj picker entries.
///
/// Returns `["None", "No offload" (checkbox), <one entry per discovered
/// projector>...]`. The checkbox is always listed, even with no projector
/// selected, so the option stays discoverable; the flag itself is only passed to
/// llama-server once a projector is configured.
///
/// The selected model's own directory is scanned first — a projector almost
/// always sits beside the weights it belongs to — then every configured
/// `models_dirs` entry, so a projector kept elsewhere stays reachable now that
/// there is no free-text entry. Candidates are `*mmproj*.gguf`, deduplicated
/// by path across both roots.
pub fn mmproj_entries(
    model_dir: Option<&Path>,
    models_dirs: &[PathBuf],
    no_offload: bool,
) -> Vec<ListPickerEntry> {
    let mut entries = vec![
        ListPickerEntry::with_value(crate::t!("dialog.mmproj.none"), String::new()),
        ListPickerEntry {
            primary: crate::t!("dialog.mmproj.no_offload").to_string(),
            secondary: Some(crate::t!("dialog.mmproj.no_offload_hint").to_string()),
            value: MMPROJ_NO_OFFLOAD_VALUE.to_string(),
            checkbox: Some(no_offload),
        },
    ];
    let mut seen = HashSet::new();

    if let Some(dir) = model_dir {
        push_mmproj_files(&mut entries, dir, &mut seen);
    }
    for dir in models_dirs {
        push_mmproj_files(&mut entries, dir, &mut seen);
    }
    entries
}

/// Append the projectors found under `dir`, skipping paths already added from
/// an earlier root.
fn push_mmproj_files(entries: &mut Vec<ListPickerEntry>, dir: &Path, seen: &mut HashSet<PathBuf>) {
    let found =
        crate::tui::event::overlay::directory_picker::scan_files_recursive(dir, &is_mmproj_gguf);
    for file in found {
        if seen.insert(file.path.clone()) {
            entries.push(ListPickerEntry {
                primary: file.display,
                secondary: Some(format_size(file.size)),
                value: file.path.to_string_lossy().to_string(),
                checkbox: None,
            });
        }
    }
}

/// A candidate projector: a `.gguf` whose file name marks it as a projector.
fn is_mmproj_gguf(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gguf"))
        && path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(crate::models::is_mmproj_filename)
}

// ── Simple helper for the server settings panel (tabbed.rs) ──────────────────

/// Render a single setting line for the server settings panel.
#[allow(clippy::too_many_arguments)]
pub fn add_setting(
    lines: &mut Vec<Line<'static>>,
    total_count: &mut usize,
    _settings: &ModelSettings,
    _cached: &ModelSettings,
    selected_line_idx: &mut usize,
    selected_content_line: &mut usize,
    idx: usize,
    name: &str,
    val: &str,
    selected: usize,
    _edit_buf: &str,
    _editing: bool,
    disabled: bool,
) {
    let current_line = lines.len();
    let name_style = if disabled {
        Style::default().fg(GRAY)
    } else {
        Style::default().fg(ACCENT)
    };
    let val_style = if disabled {
        Style::default().fg(GRAY)
    } else {
        Style::default().fg(WHITE)
    };
    if idx == selected {
        *selected_line_idx = current_line;
        *selected_content_line = current_line;
        lines.push(Line::from(vec![
            Span::styled(
                "> ",
                Style::default().fg(ACCENT).add_modifier(if disabled {
                    Modifier::DIM
                } else {
                    Modifier::BOLD
                }),
            ),
            Span::styled(format!("{name}: "), name_style),
            Span::styled(
                val.to_string(),
                Style::default()
                    .fg(BLACK)
                    .bg(ACCENT)
                    .add_modifier(Modifier::BOLD),
            ),
        ]));
    } else {
        lines.push(Line::from(vec![
            Span::styled("  ", name_style),
            Span::styled(format!("{name}: "), name_style),
            Span::styled(val.to_string(), val_style),
        ]));
    }
    *total_count += 1;
}

/// Build a list of setting names that differ between a profile and the current settings.
pub fn profile_settings_parts(profile: &Profile, current: &ModelSettings) -> Vec<String> {
    let mut parts = Vec::new();
    let s = &profile.settings;

    // ── Integers ──────────────────────────────────────────────────────────
    diff_int!(parts, s, current, context_length, "ctx");
    diff_int!(parts, s, current, cont_batching, "cont_batching");
    diff_int!(parts, s, current, threads, "threads");
    diff_int!(parts, s, current, batch_size, "batch");
    diff_int!(parts, s, current, ubatch_size, "ubatch");
    diff_int!(parts, s, current, parallel, "parallel");
    diff_option!(parts, s, current, max_concurrent_predictions, "concurrent");
    diff_int!(parts, s, current, cache_reuse, "cache_reuse");
    diff_option!(parts, s, current, max_tokens, "max_tokens");
    diff_int!(parts, s, current, draft_tokens, "draft_tokens");

    diff_int!(parts, s, current, keep, "keep");
    if let Some(v) = &s.devices
        && v != &current.devices
    {
        parts.push(format!("devices={}", v.join(",")));
    }
    diff_int!(parts, s, current, expert_count, "expert_count");
    diff_int!(parts, s, current, seed, "seed");
    diff_int!(parts, s, current, top_k, "top_k");
    diff_int!(parts, s, current, repeat_last_n, "repeat_last_n");

    // ── Floats ────────────────────────────────────────────────────────────
    diff_float!(parts, s, current, temperature, "temp");
    diff_float!(parts, s, current, top_p, "top_p");
    diff_float!(parts, s, current, min_p, "min_p");
    diff_float!(parts, s, current, typical_p, "typical_p");
    diff_float!(parts, s, current, repeat_penalty, "rep_pen");
    diff_option_float!(parts, s, current, presence_penalty, "pres_pen");
    diff_option_float!(parts, s, current, frequency_penalty, "freq_pen");
    diff_float!(parts, s, current, rope_scale, "rope_scale");
    diff_float!(parts, s, current, rope_freq_base, "rope_freq_base");
    diff_float!(parts, s, current, rope_freq_scale, "rope_freq_scale");

    // ── Bools ─────────────────────────────────────────────────────────────
    diff_int!(parts, s, current, swa_full, "swa_full");
    diff_int!(parts, s, current, uniform_cache, "uniform_cache");
    diff_int!(parts, s, current, kv_cache_offload, "kv_cache_offload");
    diff_int!(parts, s, current, mmproj_no_offload, "mmproj_no_offload");
    diff_int!(parts, s, current, fit, "fit");
    diff_int!(parts, s, current, embedding, "embedding");
    diff_int!(parts, s, current, flash_attn, "flash_attn");
    diff_int!(parts, s, current, jinja, "jinja");
    diff_int!(parts, s, current, auto_chat_template, "auto_chat_template");
    diff_int!(parts, s, current, ignore_eos, "ignore_eos");
    diff_int!(parts, s, current, rope_yarn_enabled, "yarn_enabled");
    diff_int!(parts, s, current, cache_prompt, "cache_prompt");
    diff_int!(parts, s, current, webui, "webui");
    // ── Strings ───────────────────────────────────────────────────────────
    diff_string!(parts, s, current, system_prompt_preset_name, "preset");
    diff_string!(parts, s, current, tensor_split, "tensor_split");
    diff_string!(parts, s, current, rpc, "rpc");
    if s.chat_template != current.chat_template
        && let Some(ref v) = s.chat_template
    {
        let filename = std::path::Path::new(v)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(v);
        parts.push(format!("chat_template={}", filename));
    }
    diff_option!(
        parts,
        s,
        current,
        chat_template_kwargs,
        "chat_template_kwargs"
    );
    diff_option!(parts, s, current, llama_cpp_version_cpu, "llama_cpp_cpu");
    diff_option!(
        parts,
        s,
        current,
        llama_cpp_version_vulkan,
        "llama_cpp_vulkan"
    );
    diff_option!(parts, s, current, llama_cpp_version_rocm, "llama_cpp_rocm");
    diff_option!(
        parts,
        s,
        current,
        llama_cpp_version_rocm_lemonade,
        "llama_cpp_rocm_lemonade"
    );
    diff_option!(
        parts,
        s,
        current,
        llama_cpp_version_strix_halo,
        "llama_cpp_strix_halo"
    );
    diff_option!(
        parts,
        s,
        current,
        llama_cpp_strix_halo_rocm,
        "llama_cpp_strix_halo_rocm"
    );
    diff_option!(parts, s, current, llama_cpp_version_cuda, "llama_cpp_cuda");
    diff_string!(parts, s, current, spec_type, "spec_type");

    // ── Enums ─────────────────────────────────────────────────────────────
    diff_enum!(parts, s, current, load_mode, "load_mode");
    diff_enum!(parts, s, current, numa, "numa");
    diff_enum!(parts, s, current, split_mode, "split_mode");
    diff_enum!(parts, s, current, rope_scaling, "rope_scaling");
    diff_enum!(parts, s, current, cache_type, "cache_type");
    diff_option!(parts, s, current, cache_type_k, "cache_type_k");
    diff_option!(parts, s, current, cache_type_v, "cache_type_v");

    // ── Special (custom display) ──────────────────────────────────────────
    if let Some(v) = s.gpu_layers_mode
        && v != current.gpu_layers_mode
    {
        let display = match v {
            crate::models::GpuLayersMode::Auto => "Auto".to_string(),
            crate::models::GpuLayersMode::Specific(n) => n.to_string(),
            crate::models::GpuLayersMode::All => "All".to_string(),
        };
        parts.push(format!("gpu_layers={}", display));
    }
    if s.mmproj != current.mmproj
        && let Some(ref v) = s.mmproj
    {
        let fallback = v.to_string_lossy().to_string();
        let filename = v.file_name().and_then(|n| n.to_str()).unwrap_or(&fallback);
        parts.push(format!("mmproj={}", filename));
    }

    parts
}

// ── ModelSettings vs ModelSettings diff (per-model settings profiles) ────────

macro_rules! ms_diff_scalar {
    ($parts:expr, $s:expr, $c:expr, $field:ident, $label:literal) => {
        if $s.$field != $c.$field {
            $parts.push(format!("{}={}", $label, $s.$field));
        }
    };
}
macro_rules! ms_diff_float {
    ($parts:expr, $s:expr, $c:expr, $field:ident, $label:literal) => {
        if ($s.$field - $c.$field).abs() > 0.001 {
            $parts.push(format!("{}={:.2}", $label, $s.$field));
        }
    };
}
macro_rules! ms_diff_option {
    ($parts:expr, $s:expr, $c:expr, $field:ident, $label:literal) => {
        if $s.$field != $c.$field
            && let Some(ref v) = $s.$field
        {
            $parts.push(format!("{}={}", $label, v));
        }
    };
}

/// Build a list of "field=value" parts for the fields that differ between
/// the current settings and a per-model settings profile (both full
/// `ModelSettings`). Used by the LLM settings profile picker to preview
/// what applying the profile would change.
pub fn model_settings_diff_parts(current: &ModelSettings, profile: &ModelSettings) -> Vec<String> {
    let mut parts = Vec::new();
    let s = profile;

    // ── Integers ──────────────────────────────────────────────────────────
    if s.context_length != current.context_length {
        parts.push(format!(
            "ctx={}",
            format_context_k(s.context_length, s.rope_yarn_enabled, s.rope_scale)
        ));
    }
    ms_diff_scalar!(parts, s, current, threads, "threads");
    ms_diff_scalar!(parts, s, current, batch_size, "batch");
    ms_diff_scalar!(parts, s, current, ubatch_size, "ubatch");
    ms_diff_scalar!(parts, s, current, parallel, "parallel");
    ms_diff_option!(parts, s, current, max_concurrent_predictions, "concurrent");
    ms_diff_scalar!(parts, s, current, keep, "keep");
    if s.devices != current.devices {
        parts.push(format!("devices={}", s.devices.join(",")));
    }
    ms_diff_scalar!(parts, s, current, expert_count, "experts");
    ms_diff_scalar!(parts, s, current, seed, "seed");
    ms_diff_scalar!(parts, s, current, top_k, "top_k");
    ms_diff_scalar!(parts, s, current, repeat_last_n, "repeat_last_n");
    ms_diff_scalar!(parts, s, current, cache_reuse, "cache_reuse");
    ms_diff_scalar!(parts, s, current, draft_tokens, "draft_tokens");
    ms_diff_option!(parts, s, current, max_tokens, "max_tokens");

    // ── Floats ────────────────────────────────────────────────────────────
    ms_diff_float!(parts, s, current, temperature, "temp");
    ms_diff_float!(parts, s, current, top_p, "top_p");
    ms_diff_float!(parts, s, current, min_p, "min_p");
    ms_diff_float!(parts, s, current, typical_p, "typical_p");
    ms_diff_float!(parts, s, current, repeat_penalty, "rep_pen");
    ms_diff_option!(parts, s, current, presence_penalty, "pres_pen");
    ms_diff_option!(parts, s, current, frequency_penalty, "freq_pen");
    ms_diff_float!(parts, s, current, rope_scale, "rope_scale");
    ms_diff_float!(parts, s, current, rope_freq_base, "rope_freq_base");
    ms_diff_float!(parts, s, current, rope_freq_scale, "rope_freq_scale");

    // ── Bools ─────────────────────────────────────────────────────────────
    ms_diff_scalar!(parts, s, current, swa_full, "swa_full");
    ms_diff_scalar!(parts, s, current, uniform_cache, "uniform_cache");
    ms_diff_scalar!(parts, s, current, kv_cache_offload, "kv_cache_offload");
    ms_diff_scalar!(parts, s, current, mmproj_no_offload, "mmproj_no_offload");
    ms_diff_scalar!(parts, s, current, fit, "fit");
    ms_diff_scalar!(parts, s, current, embedding, "embedding");
    ms_diff_scalar!(parts, s, current, flash_attn, "flash_attn");
    ms_diff_scalar!(parts, s, current, jinja, "jinja");
    ms_diff_scalar!(parts, s, current, auto_chat_template, "auto_chat_template");
    ms_diff_scalar!(parts, s, current, ignore_eos, "ignore_eos");
    ms_diff_scalar!(parts, s, current, rope_yarn_enabled, "yarn_enabled");
    ms_diff_scalar!(parts, s, current, cache_prompt, "cache_prompt");
    ms_diff_scalar!(parts, s, current, webui, "webui");

    // ── Strings ───────────────────────────────────────────────────────────
    ms_diff_scalar!(parts, s, current, system_prompt_preset_name, "preset");
    ms_diff_scalar!(parts, s, current, tensor_split, "tensor_split");
    ms_diff_scalar!(parts, s, current, rpc, "rpc");
    ms_diff_scalar!(parts, s, current, spec_type, "spec_type");
    if s.chat_template != current.chat_template
        && let Some(ref v) = s.chat_template
    {
        let filename = std::path::Path::new(v)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(v);
        parts.push(format!("chat_template={}", filename));
    }
    ms_diff_option!(
        parts,
        s,
        current,
        chat_template_kwargs,
        "chat_template_kwargs"
    );

    // ── Option paths / version tags ───────────────────────────────────────
    if s.lora != current.lora
        && let Some(ref v) = s.lora
    {
        let fallback = v.to_string_lossy().to_string();
        let filename = v.file_name().and_then(|n| n.to_str()).unwrap_or(&fallback);
        parts.push(format!("lora={}", filename));
    }
    if s.lora_scaled != current.lora_scaled
        && let Some((ref v, scale)) = s.lora_scaled
    {
        let fallback = v.to_string_lossy().to_string();
        let filename = v.file_name().and_then(|n| n.to_str()).unwrap_or(&fallback);
        parts.push(format!("lora={}@{:.2}", filename, scale));
    }
    if s.mmproj != current.mmproj
        && let Some(ref v) = s.mmproj
    {
        let fallback = v.to_string_lossy().to_string();
        let filename = v.file_name().and_then(|n| n.to_str()).unwrap_or(&fallback);
        parts.push(format!("mmproj={}", filename));
    }
    ms_diff_option!(parts, s, current, llama_cpp_version_cpu, "llama_cpp_cpu");
    ms_diff_option!(
        parts,
        s,
        current,
        llama_cpp_version_vulkan,
        "llama_cpp_vulkan"
    );
    ms_diff_option!(parts, s, current, llama_cpp_version_rocm, "llama_cpp_rocm");
    ms_diff_option!(
        parts,
        s,
        current,
        llama_cpp_version_rocm_lemonade,
        "llama_cpp_rocm_lemonade"
    );
    ms_diff_option!(
        parts,
        s,
        current,
        llama_cpp_version_strix_halo,
        "llama_cpp_strix_halo"
    );
    ms_diff_option!(
        parts,
        s,
        current,
        llama_cpp_strix_halo_rocm,
        "llama_cpp_strix_halo_rocm"
    );
    ms_diff_option!(parts, s, current, llama_cpp_version_cuda, "llama_cpp_cuda");

    // ── Enums ─────────────────────────────────────────────────────────────
    if s.gpu_layers_mode != current.gpu_layers_mode {
        let display = match s.gpu_layers_mode {
            GpuLayersMode::Auto => "Auto".to_string(),
            GpuLayersMode::Specific(n) => n.to_string(),
            GpuLayersMode::All => "All".to_string(),
        };
        parts.push(format!("gpu_layers={}", display));
    }
    ms_diff_scalar!(parts, s, current, load_mode, "load_mode");
    ms_diff_scalar!(parts, s, current, numa, "numa");
    ms_diff_scalar!(parts, s, current, split_mode, "split_mode");
    ms_diff_scalar!(parts, s, current, rope_scaling, "rope_scaling");
    ms_diff_scalar!(parts, s, current, cache_type, "cache_type");
    ms_diff_option!(parts, s, current, cache_type_k, "cache_type_k");
    ms_diff_option!(parts, s, current, cache_type_v, "cache_type_v");
    ms_diff_scalar!(parts, s, current, backend, "backend");

    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tensor_split_entries_two_gpus() {
        let entries = tensor_split_entries(&[24, 16], "");
        // Auto + Equal + Manual
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].1, "24,16");
        assert_eq!(entries[1].1, "1,1");
        assert_eq!(entries[2].1, "");
    }

    #[test]
    fn tensor_split_entries_single_gpu_no_auto() {
        let entries = tensor_split_entries(&[24], "8");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].1, "1,1");
        assert_eq!(entries[1].1, "8");
    }

    #[test]
    fn tensor_split_entries_no_gpus() {
        let entries = tensor_split_entries(&[], "");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].1, "1,1");
        assert_eq!(entries[1].1, "");
    }

    #[test]
    fn tensor_split_entries_three_gpus_equal() {
        let entries = tensor_split_entries(&[24, 16, 8], "");
        assert_eq!(entries[0].1, "24,16,8");
        assert_eq!(entries[1].1, "1,1,1");
    }

    #[test]
    fn is_valid_tensor_split_cases() {
        assert!(is_valid_tensor_split(""));
        assert!(is_valid_tensor_split("  "));
        assert!(is_valid_tensor_split("24,16"));
        assert!(is_valid_tensor_split("0.5:0.5"));
        assert!(is_valid_tensor_split("1"));
        assert!(is_valid_tensor_split(" 24 , 16 "));
        assert!(!is_valid_tensor_split("abc"));
        assert!(!is_valid_tensor_split("24,,16"));
        assert!(!is_valid_tensor_split("-1,2"));
        assert!(!is_valid_tensor_split("24,"));
    }

    #[test]
    fn tensor_split_shown_when_split_mode_tensor() {
        let mut s = ModelSettings::default();
        s.split_mode = SplitMode::Tensor;
        let fields = filtered_fields(false, &s);
        assert!(fields.iter().any(|f| f.id == "tensor_split"));

        s.split_mode = SplitMode::Layer;
        let fields = filtered_fields(false, &s);
        assert!(!fields.iter().any(|f| f.id == "tensor_split"));

        // Expert mode always shows it
        let fields = filtered_fields(true, &s);
        assert!(fields.iter().any(|f| f.id == "tensor_split"));
    }

    #[test]
    fn tensor_split_ctrl_e_clears_value() {
        // The tensor_split field must expose a ctrl_e_toggle that clears the value.
        let fields = all_fields();
        let f = fields
            .iter()
            .find(|f| f.id == "tensor_split")
            .expect("tensor_split field");
        let toggle = f.ctrl_e_toggle.expect("tensor_split ctrl_e_toggle wired");

        let mut s = ModelSettings::default();
        s.tensor_split = "24,16".to_string();
        toggle(&mut s);
        assert_eq!(s.tensor_split, "");

        // Idempotent: clearing an already-empty value stays empty.
        toggle(&mut s);
        assert_eq!(s.tensor_split, "");
    }

    // ── MMProj field ─────────────────────────────────────────────────

    #[test]
    fn mmproj_field_is_expert_only() {
        let s = ModelSettings::default();
        assert!(
            !filtered_fields(false, &s).iter().any(|f| f.id == "mmproj"),
            "mmproj must be hidden outside expert mode"
        );
        assert!(
            filtered_fields(true, &s).iter().any(|f| f.id == "mmproj"),
            "mmproj must be visible in expert mode"
        );
    }

    #[test]
    fn mmproj_field_display_and_dirty() {
        let fields = all_fields();
        let f = fields
            .iter()
            .find(|f| f.id == "mmproj")
            .expect("mmproj field");

        let mut s = ModelSettings::default();
        assert_eq!(f.display(&s), crate::t!("dialog.mmproj.none"));
        assert!(!f.is_dirty(&s, &ModelSettings::default()));

        s.mmproj = Some(PathBuf::from("/models/qwen2-vl/mmproj-F16.gguf"));
        // Display shows the file name, not the full path.
        assert_eq!(f.display(&s), "mmproj-F16.gguf");
        assert!(f.is_dirty(&s, &ModelSettings::default()));

        // Same path => not dirty.
        assert!(!f.is_dirty(&s, &s));
    }

    #[test]
    fn mmproj_apply_edit_parses_path_and_clears_on_empty() {
        let fields = all_fields();
        let f = fields
            .iter()
            .find(|f| f.id == "mmproj")
            .expect("mmproj field");

        let mut s = ModelSettings::default();
        f.apply_edit(&mut s, "  /models/mmproj-F16.gguf  ");
        assert_eq!(
            s.mmproj.as_deref(),
            Some(Path::new("/models/mmproj-F16.gguf"))
        );

        // Whitespace-only clears the value.
        f.apply_edit(&mut s, "   ");
        assert_eq!(s.mmproj, None);
    }

    #[test]
    fn mmproj_ctrl_e_clears_value() {
        let fields = all_fields();
        let f = fields
            .iter()
            .find(|f| f.id == "mmproj")
            .expect("mmproj field");
        let toggle = f.ctrl_e_toggle.expect("mmproj ctrl_e_toggle wired");

        let mut s = ModelSettings::default();
        s.mmproj = Some(PathBuf::from("/models/mmproj-F16.gguf"));
        toggle(&mut s);
        assert_eq!(s.mmproj, None);

        // Idempotent.
        toggle(&mut s);
        assert_eq!(s.mmproj, None);
    }

    #[test]
    fn mmproj_entries_without_any_root_is_none_plus_checkbox() {
        // No model selected and no models dirs => "None" plus the offload
        // checkbox, which is always listed even with no projector selected.
        let entries = mmproj_entries(None, &[], true);
        assert_eq!(entries.len(), 2, "entries: {:#?}", entries);
        assert_eq!(entries[0].primary, crate::t!("dialog.mmproj.none"));
        assert_eq!(entries[0].value, "");
        assert_eq!(entries[0].checkbox, None);
        assert_eq!(entries[1].primary, crate::t!("dialog.mmproj.no_offload"));
        assert_eq!(entries[1].value, MMPROJ_NO_OFFLOAD_VALUE);
        assert_eq!(entries[1].checkbox, Some(true));
        // The unchecked state is reflected from the settings value.
        assert_eq!(mmproj_entries(None, &[], false)[1].checkbox, Some(false));
    }

    #[test]
    fn mmproj_entries_scans_model_dir_first_and_dedupes() {
        let base =
            std::env::temp_dir().join(format!("llm-manager-mmproj-root-{}", std::process::id()));
        let model_dir = base.join("model");
        let other = base.join("other");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&model_dir).expect("create model dir");
        std::fs::create_dir_all(&other).expect("create other dir");
        std::fs::write(model_dir.join("mmproj-A.gguf"), b"x").expect("write");
        std::fs::write(other.join("mmproj-B.gguf"), b"y").expect("write");

        // "None" + the checkbox come first, then the model's own directory,
        // then models_dirs.
        let entries = mmproj_entries(Some(&model_dir), &[other.clone()], true);
        assert_eq!(entries.len(), 4, "entries: {:#?}", entries);
        assert_eq!(entries[2].primary, "mmproj-A.gguf");
        assert_eq!(entries[3].primary, "mmproj-B.gguf");

        // The model dir alone is enough; models_dirs may be empty.
        let entries = mmproj_entries(Some(&model_dir), &[], true);
        assert_eq!(entries.len(), 3, "entries: {:#?}", entries);
        assert_eq!(entries[2].primary, "mmproj-A.gguf");

        // The same directory as both roots must not be listed twice.
        let entries = mmproj_entries(Some(&model_dir), &[model_dir.clone()], true);
        assert_eq!(entries.len(), 3, "entries: {:#?}", entries);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn mmproj_entries_finds_projectors_recursively() {
        let dir =
            std::env::temp_dir().join(format!("llm-manager-mmproj-test-{}", std::process::id()));
        let nested = dir.join("Qwen").join("Vision");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&nested).expect("create temp tree");
        std::fs::write(dir.join("mmproj-F16.gguf"), b"x").expect("write");
        std::fs::write(nested.join("mmproj-model-f16.gguf"), b"yy").expect("write");
        // Not a projector: must be ignored.
        std::fs::write(dir.join("model-Q4_K_M.gguf"), b"zzz").expect("write");
        // Projector name but wrong extension: must be ignored.
        std::fs::write(dir.join("mmproj.txt"), b"q").expect("write");

        let entries = mmproj_entries(None, &[dir.clone()], true);
        // "None" + the checkbox + the 2 projectors, and nothing else.
        assert_eq!(entries.len(), 4, "entries: {:#?}", entries);
        assert_eq!(entries[0].primary, crate::t!("dialog.mmproj.none"));
        let mut found: Vec<String> = entries[2..].iter().map(|e| e.primary.clone()).collect();
        // Same case-insensitive ordering the scanner uses.
        found.sort_by_key(|s| s.to_lowercase());
        assert_eq!(
            found,
            vec!["mmproj-F16.gguf", "Qwen/Vision/mmproj-model-f16.gguf"]
        );
        // Sizes are reported as the secondary label.
        assert!(entries[2].secondary.is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mmproj_entries_respects_scan_depth_cap() {
        use crate::tui::event::overlay::directory_picker::SCAN_MAX_DEPTH;

        let dir =
            std::env::temp_dir().join(format!("llm-manager-mmproj-depth-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // Build a tree deeper than the shared scan cap.
        let mut deep = dir.clone();
        for i in 0..(SCAN_MAX_DEPTH + 3) {
            deep = deep.join(format!("d{i}"));
        }
        std::fs::create_dir_all(&deep).expect("create deep tree");
        std::fs::write(deep.join("mmproj-F16.gguf"), b"x").expect("write");

        let entries = mmproj_entries(None, &[dir.clone()], true);
        // The projector is below the depth cap, so only "None" + the checkbox.
        assert_eq!(entries.len(), 2, "entries: {:#?}", entries);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
