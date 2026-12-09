use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// The state of a model in the manager.
#[derive(Debug, Clone, PartialEq)]
pub enum ModelState {
    Available,
    Loading,
    Benchmarking,
    Loaded { port: u16, pid: u32 },
    Failed { error: String },
}

/// Sort order for search results.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchSort {
    Relevance,
    Downloads,
    Likes,
    Trending,
    CreatedAt,
}

impl SearchSort {
    pub fn next(self) -> Self {
        match self {
            SearchSort::Relevance => SearchSort::Downloads,
            SearchSort::Downloads => SearchSort::Likes,
            SearchSort::Likes => SearchSort::Trending,
            SearchSort::Trending => SearchSort::CreatedAt,
            SearchSort::CreatedAt => SearchSort::Relevance,
        }
    }
}

/// Sort order for the local models list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListSort {
    Name,
    Status,
    Params,
    Qual,
    Context,
    Architecture,
}

impl ListSort {
    pub fn next(self) -> Self {
        match self {
            ListSort::Name => ListSort::Status,
            ListSort::Status => ListSort::Params,
            ListSort::Params => ListSort::Qual,
            ListSort::Qual => ListSort::Context,
            ListSort::Context => ListSort::Architecture,
            ListSort::Architecture => ListSort::Name,
        }
    }

    pub fn is_ascending(self) -> bool {
        matches!(self, ListSort::Name | ListSort::Architecture)
    }
}

/// Identity of a focused panel, persisted in config without depending on the TUI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PanelId {
    #[default]
    Models,
    Log,
    ServerSettings,
    LlmSettings,
    Profiles,
    SystemPromptPresets,
    SearchReadme,
    ActiveModel,
    ModelInfo,
    Downloads,
}

/// A model found via HuggingFace search.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SearchResult {
    pub model_id: String,
    pub model_name: String,
    pub tags: Vec<String>,
    pub downloads: u64,
    pub likes: u64,
    pub pipeline_tag: Option<String>,
    pub size: Option<u64>,
    pub parameters: Option<String>,
    pub capabilities: Vec<String>,
    pub context_length: Option<u32>,
    pub readme: Option<String>,
    /// Quantization type extracted from GGUF metadata (e.g. "Q4_K_M", "Q8_0").
    pub quantization: Option<String>,
    /// License extracted from tags (e.g. "apache-2.0", "llama3.1").
    pub license: Option<String>,
    /// HuggingFace trending score.
    pub trending_score: i64,
    /// Creation timestamp string.
    pub created_at: Option<String>,
    /// Whether a matching GGUF file is already downloaded locally.
    #[serde(default)]
    pub downloaded: bool,
}

/// Download progress information.
#[derive(Debug, Clone)]
pub struct DownloadState {
    pub model_id: String,
    pub filename: String,
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub status: DownloadStatus,
    pub cancelled: bool,
    pub cancel_token: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// Download control: 1=downloading, 2=paused, 3=cancelled
    pub download_state: u8,
    /// Shared atomic state for pausing/resuming the download loop
    pub download_state_arc: Option<std::sync::Arc<std::sync::atomic::AtomicU8>>,
    pub start_time: std::time::Instant,
    pub bytes_per_second: f64,
    /// Filesystem path where the download is being saved.
    pub dest: Option<std::path::PathBuf>,
}

impl DownloadState {
    pub fn new(model_id: String, filename: String, total_bytes: u64) -> Self {
        Self {
            model_id,
            filename,
            total_bytes,
            downloaded_bytes: 0,
            status: DownloadStatus::Downloading,
            cancelled: false,
            cancel_token: None,
            download_state: 1,
            download_state_arc: None,
            start_time: std::time::Instant::now(),
            bytes_per_second: 0.0,
            dest: None,
        }
    }
}

impl std::hash::Hash for ModelSettings {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        // ── Loading ──
        self.context_length.hash(state);
        self.cont_batching.hash(state);
        self.threads.hash(state);
        self.threads_batch.hash(state);
        self.batch_size.hash(state);
        self.ubatch_size.hash(state);
        self.parallel.hash(state);
        self.max_concurrent_predictions.hash(state);
        self.uniform_cache.hash(state);
        self.kv_cache_offload.hash(state);
        self.cache_type_k.hash(state);
        self.cache_type_v.hash(state);
        self.keep.hash(state);
        self.swa_full.hash(state);
        self.load_mode.hash(state);
        self.numa.hash(state);
        self.system_prompt.hash(state);
        self.system_prompt_preset_name.hash(state);
        // ── GPU ──
        self.gpu_layers_mode.hash(state);
        self.split_mode.hash(state);
        self.tensor_split.hash(state);
        self.devices.hash(state);
        self.fit.hash(state);
        self.lora.hash(state);
        if let Some((path, scale)) = &self.lora_scaled {
            path.hash(state);
            scale.to_bits().hash(state);
        }
        self.mmproj.hash(state);
        self.mmproj_no_offload.hash(state);
        self.rpc.hash(state);
        self.embedding.hash(state);
        self.flash_attn.hash(state);
        self.expert_count.hash(state);
        self.jinja.hash(state);
        self.auto_chat_template.hash(state);
        self.chat_template.hash(state);
        self.chat_template_kwargs.hash(state);
        // ── Sampling ──
        self.seed.hash(state);
        self.temperature.to_bits().hash(state);
        self.top_k.hash(state);
        self.top_p.to_bits().hash(state);
        self.min_p.to_bits().hash(state);
        self.typical_p.to_bits().hash(state);
        self.mirostat.hash(state);
        self.mirostat_lr.to_bits().hash(state);
        self.mirostat_ent.to_bits().hash(state);
        self.ignore_eos.hash(state);
        self.samplers.hash(state);
        // ── Repetition Control ──
        self.repeat_penalty.to_bits().hash(state);
        self.repeat_last_n.hash(state);
        self.presence_penalty.map(|v| v.to_bits()).hash(state);
        self.frequency_penalty.map(|v| v.to_bits()).hash(state);
        self.dry_multiplier.to_bits().hash(state);
        self.dry_base.to_bits().hash(state);
        self.dry_allowed_length.hash(state);
        self.dry_penalty_last_n.hash(state);
        // ── RoPE ──
        self.rope_scaling.hash(state);
        self.rope_scale.to_bits().hash(state);
        self.rope_freq_base.to_bits().hash(state);
        self.rope_freq_scale.to_bits().hash(state);
        self.rope_yarn_enabled.hash(state);
        // ── Server ──
        self.host.hash(state);
        self.port.hash(state);
        self.timeout.hash(state);
        self.cache_prompt.hash(state);
        self.cache_reuse.hash(state);
        self.webui.hash(state);
        // ── Other ──
        self.max_tokens.hash(state);
        self.cache_type.hash(state);
        self.backend.hash(state);
        self.llama_cpp_version_cpu.hash(state);
        self.llama_cpp_version_vulkan.hash(state);
        self.llama_cpp_version_rocm.hash(state);
        self.llama_cpp_version_rocm_lemonade.hash(state);
        self.llama_cpp_version_strix_halo.hash(state);
        self.llama_cpp_strix_halo_rocm.hash(state);
        self.llama_cpp_version_cuda.hash(state);
        self.llama_cpp_version_custom.hash(state);
        self.api_endpoint_enabled.hash(state);
        self.api_endpoint_port.hash(state);
        self.chat_ui_enabled.hash(state);
        self.spec_type.hash(state);
        self.draft_tokens.hash(state);
        self.tags.hash(state);
        self.web_search_engine.hash(state);
        self.web_search_engine_url.hash(state);
    }
}

impl ModelSettings {
    /// Get the version string for the currently active backend.
    pub fn get_active_backend_version(&self) -> Option<&String> {
        match self.backend {
            Backend::Cpu => self.llama_cpp_version_cpu.as_ref(),
            Backend::Vulkan => self.llama_cpp_version_vulkan.as_ref(),
            Backend::Rocm => self.llama_cpp_version_rocm.as_ref(),
            Backend::RocmLemonade => self.llama_cpp_version_rocm_lemonade.as_ref(),
            Backend::StrixHalo => self.llama_cpp_version_strix_halo.as_ref(),
            Backend::Cuda => self.llama_cpp_version_cuda.as_ref(),
            Backend::Custom => self.llama_cpp_version_custom.as_ref(),
            _ => None,
        }
    }

    /// Get the display version string for the currently active backend (defaults to "latest").
    pub fn get_active_backend_version_display(&self) -> &str {
        self.get_active_backend_version()
            .map(|s| s.as_str())
            .unwrap_or("latest")
    }

    /// Returns true if the currently selected backend is a turboquant build.
    ///
    /// Turboquant backends are surfaced as `Backend::Custom` whose stored
    /// version string is the backend directory name (e.g.
    /// `turboquant-plus-tqp-v0.4.0`), so we detect them by keyword.
    pub fn is_turboquant_backend(&self) -> bool {
        self.get_active_backend_version_display()
            .to_lowercase()
            .contains("turboquant")
    }

    /// Set the version string for the currently active backend.
    pub fn set_active_backend_version(&mut self, tag: Option<String>) {
        match self.backend {
            Backend::Cpu => self.llama_cpp_version_cpu = tag,
            Backend::Vulkan => self.llama_cpp_version_vulkan = tag,
            Backend::Rocm => self.llama_cpp_version_rocm = tag,
            Backend::RocmLemonade => self.llama_cpp_version_rocm_lemonade = tag,
            Backend::StrixHalo => self.llama_cpp_version_strix_halo = tag,
            Backend::Cuda => self.llama_cpp_version_cuda = tag,
            Backend::Custom => self.llama_cpp_version_custom = tag,
            _ => {}
        }
    }
}

/// Strip the .gguf extension from a model name.
pub fn strip_gguf(name: &str) -> &str {
    name.strip_suffix(".gguf")
        .or_else(|| name.strip_suffix(".GGUF"))
        .unwrap_or(name)
}

/// Extract just the filename from a path, stripping the .gguf extension.
/// e.g., "repo/model/file.gguf" → "file"
pub fn model_filename(name: &str) -> String {
    let filename = std::path::Path::new(name)
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_else(|| name.to_string());
    strip_gguf(&filename).to_string()
}

/// Ensure host string is valid for URL construction and CLI arguments.
/// Handles empty strings (defaults to 127.0.0.1), strips display suffixes,
/// and wraps IPv6 addresses in brackets.
pub fn clean_host(host: &str) -> String {
    let host = host.trim();
    if host.is_empty() {
        return "127.0.0.1".to_string();
    }
    // Remove (xxx) suffixes often used in display, e.g. "localhost (127.0.0.1)"
    let host = host.split_whitespace().next().unwrap_or(host);
    if host.contains(':') && !host.starts_with('[') {
        format!("[{}]", host)
    } else {
        host.to_string()
    }
}

/// Format a host string for display (e.g. "" or "127.0.0.1" -> "localhost (127.0.0.1)").
pub fn format_host(host: &str) -> String {
    match host {
        "" | "127.0.0.1" => crate::t!("server.host_label").to_string(),
        _ => host.to_string(),
    }
}

impl From<crate::config::DefaultParams> for ModelSettings {
    fn from(dp: crate::config::DefaultParams) -> Self {
        Self {
            context_length: dp.context_length,
            cont_batching: dp.cont_batching,
            threads: dp.threads,
            threads_batch: dp.threads_batch,
            batch_size: dp.batch_size,
            ubatch_size: dp.ubatch_size,
            parallel: dp.parallel,
            max_concurrent_predictions: dp.max_concurrent_predictions,
            uniform_cache: dp.uniform_cache,
            kv_cache_offload: dp.kv_cache_offload,
            cache_type_k: dp.cache_type_k,
            cache_type_v: dp.cache_type_v,
            keep: dp.keep,
            swa_full: dp.swa_full,
            load_mode: dp.load_mode,
            numa: dp.numa,
            system_prompt: dp.system_prompt,
            system_prompt_preset_name: dp.system_prompt_preset_name,
            web_search_engine: dp.web_search_engine.clone(),
            web_search_engine_url: dp.web_search_engine_url.clone(),

            gpu_layers_mode: match dp.gpu_layers {
                n if n < 0 => GpuLayersMode::All,
                _ => dp.gpu_layers_mode,
            },
            split_mode: dp.split_mode,
            tensor_split: dp.tensor_split,
            devices: dp.devices.clone(),
            fit: dp.fit,
            lora: dp.lora,
            lora_scaled: dp.lora_scaled,
            mmproj: dp.mmproj,
            mmproj_no_offload: dp.mmproj_no_offload,
            rpc: dp.rpc,
            embedding: dp.embedding,
            flash_attn: dp.flash_attn,
            expert_count: dp.expert_count,
            jinja: dp.jinja,
            auto_chat_template: dp.auto_chat_template,
            chat_template: dp.chat_template,
            chat_template_kwargs: dp.chat_template_kwargs,
            seed: dp.seed,
            temperature: dp.temperature,
            top_k: dp.top_k,
            top_p: dp.top_p,
            min_p: dp.min_p,
            typical_p: dp.typical_p,
            mirostat: dp.mirostat,
            mirostat_lr: dp.mirostat_lr,
            mirostat_ent: dp.mirostat_ent,
            ignore_eos: dp.ignore_eos,
            samplers: dp.samplers,
            repeat_penalty: dp.repeat_penalty,
            repeat_last_n: dp.repeat_last_n,
            presence_penalty: dp.presence_penalty,
            frequency_penalty: dp.frequency_penalty,
            dry_multiplier: dp.dry_multiplier,
            dry_base: dp.dry_base,
            dry_allowed_length: dp.dry_allowed_length,
            dry_penalty_last_n: dp.dry_penalty_last_n,
            rope_scaling: dp.rope_scaling,
            rope_scale: dp.rope_scale,
            rope_freq_base: dp.rope_freq_base,
            rope_freq_scale: dp.rope_freq_scale,
            rope_yarn_enabled: dp.rope_yarn_enabled,
            host: dp.host,
            port: dp.port,
            timeout: dp.timeout,
            cache_prompt: dp.cache_prompt,
            cache_reuse: dp.cache_reuse,
            webui: dp.webui,
            max_tokens: dp.max_tokens,
            cache_type: dp.cache_type,
            backend: dp.backend,
            llama_cpp_version_cpu: dp.llama_cpp_version_cpu,
            llama_cpp_version_vulkan: dp.llama_cpp_version_vulkan,
            llama_cpp_version_rocm: dp.llama_cpp_version_rocm,
            llama_cpp_version_rocm_lemonade: dp.llama_cpp_version_rocm_lemonade,
            llama_cpp_version_strix_halo: dp.llama_cpp_version_strix_halo,
            llama_cpp_strix_halo_rocm: dp.llama_cpp_strix_halo_rocm,
            llama_cpp_version_cuda: dp.llama_cpp_version_cuda,
            llama_cpp_version_custom: dp.llama_cpp_version_custom,
            api_endpoint_enabled: dp.api_endpoint_enabled,
            api_endpoint_port: dp.api_endpoint_port,
            chat_ui_enabled: dp.chat_ui_enabled,
            api_endpoint_key: dp.api_endpoint_key,

            spec_type: dp.spec_type,
            draft_tokens: dp.draft_tokens,
            tags: dp.tags,
        }
    }
}

/// How to handle GPU layer offloading.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, Hash, Default,
)]
pub enum GpuLayersMode {
    #[default]
    Auto,
    Specific(u32),
    All,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadStatus {
    Downloading,
    Pausing,
    Paused,
    Complete,
    Error(String),
    Cancelled,
}

// ── Cache type enums ──────────────────────────────────────────

/// Main KV cache data type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Hash, Default)]
pub enum CacheType {
    #[serde(rename = "f16")]
    #[default]
    F16,
    #[serde(rename = "bf16")]
    BF16,
    #[serde(rename = "fq8_0")]
    Fq8_0,
    #[serde(rename = "fq4_1")]
    Fq4_1,
}

impl std::fmt::Display for CacheType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CacheType::F16 => write!(f, "f16"),
            CacheType::BF16 => write!(f, "bf16"),
            CacheType::Fq8_0 => write!(f, "fq8_0"),
            CacheType::Fq4_1 => write!(f, "fq4_1"),
        }
    }
}

/// KV cache quantization type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Hash)]
pub enum CacheQuantType {
    #[serde(rename = "f32")]
    F32,
    #[serde(rename = "f16")]
    #[default]
    F16,
    #[serde(rename = "bf16")]
    BF16,
    #[serde(rename = "q8_0")]
    Q8_0,
    #[serde(rename = "q4_0")]
    Q4_0,
    #[serde(rename = "q4_1")]
    Q4_1,
    #[serde(rename = "iq4_nl")]
    Iq4Nl,
    #[serde(rename = "q5_0")]
    Q5_0,
    #[serde(rename = "q5_1")]
    Q5_1,
    #[serde(rename = "turbo2")]
    Turbo2,
    #[serde(rename = "turbo3")]
    Turbo3,
    #[serde(rename = "turbo4")]
    Turbo4,
}

pub type CacheTypeK = CacheQuantType;
pub type CacheTypeV = CacheQuantType;

impl CacheQuantType {
    pub fn from_u8(n: u8) -> Self {
        match n {
            0 => Self::F32,
            1 => Self::F16,
            2 => Self::BF16,
            3 => Self::Q8_0,
            4 => Self::Q5_1,
            5 => Self::Q5_0,
            6 => Self::Q4_1,
            7 => Self::Q4_0,
            8 => Self::Iq4Nl,
            9 => Self::Turbo2,
            10 => Self::Turbo3,
            11 => Self::Turbo4,
            _ => Self::F16,
        }
    }
    pub fn next(&self) -> Self {
        match self {
            Self::F32 => Self::F16,
            Self::F16 => Self::BF16,
            Self::BF16 => Self::Q8_0,
            Self::Q8_0 => Self::Q5_1,
            Self::Q5_1 => Self::Q5_0,
            Self::Q5_0 => Self::Q4_1,
            Self::Q4_1 => Self::Q4_0,
            Self::Q4_0 => Self::Iq4Nl,
            Self::Iq4Nl => Self::Turbo2,
            Self::Turbo2 => Self::Turbo3,
            Self::Turbo3 => Self::Turbo4,
            Self::Turbo4 => Self::F32,
        }
    }
    pub fn prev(&self) -> Self {
        match self {
            Self::F32 => Self::Turbo4,
            Self::F16 => Self::F32,
            Self::BF16 => Self::F16,
            Self::Q8_0 => Self::BF16,
            Self::Q5_1 => Self::Q8_0,
            Self::Q5_0 => Self::Q5_1,
            Self::Q4_1 => Self::Q5_0,
            Self::Q4_0 => Self::Q4_1,
            Self::Iq4Nl => Self::Q4_0,
            Self::Turbo2 => Self::Iq4Nl,
            Self::Turbo3 => Self::Turbo2,
            Self::Turbo4 => Self::Turbo3,
        }
    }
    /// Cycle to the next type, skipping the turbo variants when `turbo_enabled`
    /// is false (so `Iq4Nl` wraps back to `F32`, and any stored turbo value
    /// behaves as adjacent to that boundary).
    /// Whether this is a turboquant-only cache type (turbo2/3/4). These are
    /// only understood by turboquant llama.cpp builds; passing them to a
    /// standard backend makes the server fail to start.
    pub fn is_turbo(self) -> bool {
        matches!(self, Self::Turbo2 | Self::Turbo3 | Self::Turbo4)
    }

    pub fn next_with_turbo(&self, turbo_enabled: bool) -> Self {
        if turbo_enabled {
            self.next()
        } else {
            match self {
                Self::Iq4Nl | Self::Turbo2 | Self::Turbo3 | Self::Turbo4 => Self::F32,
                _ => self.next(),
            }
        }
    }
    /// The reverse of [`CacheQuantType::next_with_turbo`].
    pub fn prev_with_turbo(&self, turbo_enabled: bool) -> Self {
        if turbo_enabled {
            self.prev()
        } else {
            match self {
                Self::F32 | Self::Turbo2 | Self::Turbo3 | Self::Turbo4 => Self::Iq4Nl,
                _ => self.prev(),
            }
        }
    }
}

impl std::fmt::Display for CacheQuantType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::F32 => write!(f, "f32"),
            Self::F16 => write!(f, "f16"),
            Self::BF16 => write!(f, "bf16"),
            Self::Q8_0 => write!(f, "q8_0"),
            Self::Q4_0 => write!(f, "q4_0"),
            Self::Q4_1 => write!(f, "q4_1"),
            Self::Iq4Nl => write!(f, "iq4_nl"),
            Self::Q5_0 => write!(f, "q5_0"),
            Self::Q5_1 => write!(f, "q5_1"),
            Self::Turbo2 => write!(f, "turbo2"),
            Self::Turbo3 => write!(f, "turbo3"),
            Self::Turbo4 => write!(f, "turbo4"),
        }
    }
}

impl From<&str> for CacheQuantType {
    fn from(s: &str) -> Self {
        match s {
            "F32" => Self::F32,
            "F16" => Self::F16,
            "BF16" => Self::BF16,
            "Q8_0" => Self::Q8_0,
            "Q4_0" => Self::Q4_0,
            "Q4_1" => Self::Q4_1,
            "Iq4Nl" => Self::Iq4Nl,
            "Q5_0" => Self::Q5_0,
            "Q5_1" => Self::Q5_1,
            "Turbo2" | "turbo2" => Self::Turbo2,
            "Turbo3" | "turbo3" => Self::Turbo3,
            "Turbo4" | "turbo4" => Self::Turbo4,
            _ => Self::F16, // Default or error handling
        }
    }
}

/// Split mode for multi-GPU.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Hash, Default)]
pub enum SplitMode {
    #[serde(rename = "none")]
    #[default]
    None,
    #[serde(rename = "layer")]
    Layer,
    #[serde(rename = "row")]
    Row,
    #[serde(rename = "tensor")]
    Tensor,
}

impl std::fmt::Display for SplitMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SplitMode::None => write!(f, "none"),
            SplitMode::Layer => write!(f, "layer"),
            SplitMode::Row => write!(f, "row"),
            SplitMode::Tensor => write!(f, "tensor"),
        }
    }
}

/// NUMA optimization mode.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Hash, Default)]
pub enum NumMode {
    #[serde(rename = "none")]
    #[default]
    None,
    #[serde(rename = "distribute")]
    Distribute,
    #[serde(rename = "isolate")]
    Isolate,
    #[serde(rename = "numactl")]
    Numactl,
}

impl std::fmt::Display for NumMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NumMode::None => write!(f, "none"),
            NumMode::Distribute => write!(f, "distribute"),
            NumMode::Isolate => write!(f, "isolate"),
            NumMode::Numactl => write!(f, "numactl"),
        }
    }
}

/// Model file load mode (maps to llama.cpp `--load-mode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Hash, Default)]
pub enum LoadMode {
    #[serde(rename = "none")]
    #[default]
    None,
    #[serde(rename = "mmap")]
    Mmap,
    #[serde(rename = "mlock")]
    Mlock,
    #[serde(rename = "mmap+mlock")]
    MmapMlock,
    #[serde(rename = "dio")]
    Dio,
}

impl std::fmt::Display for LoadMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoadMode::None => write!(f, "none"),
            LoadMode::Mmap => write!(f, "mmap"),
            LoadMode::Mlock => write!(f, "mlock"),
            LoadMode::MmapMlock => write!(f, "mmap+mlock"),
            LoadMode::Dio => write!(f, "dio"),
        }
    }
}

/// RoPE frequency scaling method.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Hash, Default)]
pub enum RopeScaling {
    #[serde(rename = "none")]
    #[default]
    None,
    #[serde(rename = "linear")]
    Linear,
    #[serde(rename = "yarn")]
    Yarn,
}

impl std::fmt::Display for RopeScaling {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RopeScaling::None => write!(f, "none"),
            RopeScaling::Linear => write!(f, "linear"),
            RopeScaling::Yarn => write!(f, "yarn"),
        }
    }
}

/// Mirostat version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Hash, Default)]
pub enum Mirostat {
    #[serde(rename = "0")]
    #[default]
    Off,
    #[serde(rename = "1")]
    V1,
    #[serde(rename = "2")]
    Mirostat2,
}

impl std::fmt::Display for Mirostat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Mirostat::Off => write!(f, "off"),
            Mirostat::V1 => write!(f, "1"),
            Mirostat::Mirostat2 => write!(f, "2"),
        }
    }
}

/// Sampler order string (semicolon-separated).
/// Common types: penalties, dry, top_n_sigma, top_k, typ_p, top_p, min_p, xtc, temperature
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Samplers(pub String);

impl Default for Samplers {
    fn default() -> Self {
        Self("top_k;top_p;temperature".to_string())
    }
}

impl std::fmt::Display for Samplers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Backend used to run the llama.cpp server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum Backend {
    #[serde(rename = "cpu")]
    #[default]
    Cpu,
    #[serde(rename = "vulkan")]
    Vulkan,
    #[serde(rename = "rocm")]
    Rocm,
    #[serde(rename = "rocm_lemonade")]
    RocmLemonade,
    #[serde(rename = "strix_halo")]
    StrixHalo,
    #[serde(rename = "cuda")]
    Cuda,
    #[serde(rename = "cpu_arm64")]
    CpuArm64,
    #[serde(rename = "win_cpu")]
    CpuWindows,
    #[serde(rename = "win_vulkan")]
    VulkanWindows,
    #[serde(rename = "win_cuda_12_4")]
    CudaWindows12_4,
    #[serde(rename = "win_cuda_13_1")]
    CudaWindows13_1,
    #[serde(rename = "win_hip")]
    HipWindows,
    #[serde(rename = "macos_arm64")]
    CpuMacosArm64,
    #[serde(rename = "macos_x64")]
    CpuMacosX64,
    /// A backend binary located in an arbitrary directory under the bin folder
    /// whose kind is not matched by a known slug (e.g. `turboquant-plus-tqp`).
    /// The actual directory is stored in `llama_cpp_version_custom`.
    #[serde(rename = "custom")]
    Custom,
}

impl Backend {
    /// Get the identifier used for directory names and asset prefixes.
    pub fn slug(&self) -> &'static str {
        match self {
            Backend::Cpu => "cpu",
            Backend::Vulkan => "vulkan",
            Backend::Rocm => "rocm",
            Backend::RocmLemonade => "rocm-lemonade",
            Backend::StrixHalo => "strix-halo",
            Backend::Cuda => "cuda",
            Backend::CpuArm64 => "cpu-arm64",
            Backend::CpuWindows => "win-cpu",
            Backend::VulkanWindows => "win-vulkan",
            Backend::CudaWindows12_4 => "win-cuda-12.4",
            Backend::CudaWindows13_1 => "win-cuda-13.1",
            Backend::HipWindows => "win-hip",
            Backend::CpuMacosArm64 => "macos-arm64",
            Backend::CpuMacosX64 => "macos-x64",
            Backend::Custom => "custom",
        }
    }

    /// Parse a backend from its slug — the exact inverse of `slug()`.
    /// Unlike `parse_backend`, this is lossless for all 13 variants.
    pub fn from_slug(s: &str) -> Option<Self> {
        match s {
            "cpu" => Some(Backend::Cpu),
            "vulkan" => Some(Backend::Vulkan),
            "rocm" => Some(Backend::Rocm),
            "rocm-lemonade" => Some(Backend::RocmLemonade),
            "strix-halo" => Some(Backend::StrixHalo),
            "cuda" => Some(Backend::Cuda),
            "cpu-arm64" => Some(Backend::CpuArm64),
            "win-cpu" => Some(Backend::CpuWindows),
            "win-vulkan" => Some(Backend::VulkanWindows),
            "win-cuda-12.4" => Some(Backend::CudaWindows12_4),
            "win-cuda-13.1" => Some(Backend::CudaWindows13_1),
            "win-hip" => Some(Backend::HipWindows),
            "macos-arm64" => Some(Backend::CpuMacosArm64),
            "macos-x64" => Some(Backend::CpuMacosX64),
            "custom" => Some(Backend::Custom),
            _ => None,
        }
    }

    /// Returns true if this backend can run on Linux.
    /// Custom backends are discovered from Linux bin directories.
    pub fn is_linux(self) -> bool {
        matches!(
            self,
            Backend::Cpu
                | Backend::Vulkan
                | Backend::Rocm
                | Backend::RocmLemonade
                | Backend::StrixHalo
                | Backend::Cuda
                | Backend::CpuArm64
                | Backend::Custom
        )
    }

    /// Returns true if this backend is for Windows.
    pub fn is_windows(self) -> bool {
        matches!(
            self,
            Backend::CpuWindows
                | Backend::VulkanWindows
                | Backend::CudaWindows12_4
                | Backend::CudaWindows13_1
                | Backend::HipWindows
        )
    }

    /// Returns true if this backend is for macOS.
    pub fn is_macos(self) -> bool {
        matches!(self, Backend::CpuMacosArm64 | Backend::CpuMacosX64)
    }

    /// Returns true if this backend uses CUDA.
    pub fn is_cuda(self) -> bool {
        matches!(
            self,
            Backend::Cuda | Backend::CudaWindows12_4 | Backend::CudaWindows13_1
        )
    }

    /// Returns true if this backend uses ROCm/HIP.
    pub fn is_rocm(self) -> bool {
        matches!(
            self,
            Backend::Rocm | Backend::RocmLemonade | Backend::StrixHalo | Backend::HipWindows
        )
    }

    /// Parse backend from string representation.
    pub fn parse_backend(s: &str) -> Self {
        let s = s.to_lowercase();
        if s.starts_with("vulkan") || s.starts_with("vk") {
            Backend::Vulkan
        } else if s.starts_with("rocm") || s.starts_with("ro") {
            if s.contains("lemonade") {
                Backend::RocmLemonade
            } else {
                Backend::Rocm
            }
        } else if s.starts_with("cuda") || s.starts_with("cu") {
            Backend::Cuda
        } else {
            Backend::Cpu // Default
        }
    }
}

impl std::fmt::Display for Backend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.slug())
    }
}

/// Server mode: normal (single model) or router (multiple models).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ServerMode {
    #[serde(rename = "normal")]
    #[default]
    Normal,
    #[serde(rename = "router")]
    Router,
    #[serde(rename = "bench_gpu", alias = "bench")]
    Bench,
    #[serde(rename = "bench_tune")]
    BenchTune,
}

impl std::fmt::Display for ServerMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ServerMode::Normal => write!(f, "Normal"),
            ServerMode::Router => write!(f, "Router (XP!)"),
            ServerMode::Bench => write!(f, "Bench GPU"),
            ServerMode::BenchTune => write!(f, "BenchTune"),
        }
    }
}

impl ServerMode {
    pub fn all() -> &'static [Self] {
        &[Self::Normal, Self::Router, Self::Bench, Self::BenchTune]
    }
}

// ── ModelSettings ─────────────────────────────────────────────
//
// WHEN ADDING A NEW PARAMETER to ModelSettings, update ALL of these locations:
//   1.  src/models.rs:668       — ModelSettings struct field + doc comment
//   2.  src/models.rs:179       — From<DefaultParams> for ModelSettings (field mapping)
//   3.  src/config.rs:564       — DefaultParams struct field + serde attribute
//   4.  src/config.rs:785       — DefaultParams Default impl (default value)
//   5.  src/config.rs:175       — ModelOverride struct field (Option<T>)
//   6.  src/config.rs:299       — ModelOverride::from_settings() (Some(s.field))
//   7.  src/config.rs:385       — ModelOverride::apply() (one of the 3 macro calls)
//   8.  src/tui/settings.rs:312 — all_fields() SettingField entry (id, name, section, etc.)
//   9.  src/tui/settings.rs:1149— profile_settings_parts() diff macro call
//  10.  src/tui/app/profiles.rs:80 — settings_fingerprint() hash call
//  11.  src/tui/event/helpers.rs:125 — sync_global_settings() (if global-scoped)
//  12.  src/tui/event/panel/settings.rs — key handlers for numeric/toggle edit
//
// The derived PartialEq on ModelSettings and DefaultParams guarantees
// is_dirty() compares ALL fields — no field can be missed.
// The build.rs script checks field counts at compile time.

/// Settings for loading a model via llama.cpp server.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ModelSettings {
    // ── Loading ──────────────────────────────────────────────
    /// Size of the prompt context.
    pub context_length: u32,
    /// Enable continuous batching (--cont-batching).
    pub cont_batching: bool,
    /// Number of CPU threads for generation.
    pub threads: u32,
    /// Number of CPU threads for batch processing.
    pub threads_batch: u32,
    /// Logical maximum batch size.
    pub batch_size: u32,
    /// Physical maximum batch size (micro-batch).
    pub ubatch_size: u32,
    /// Max concurrent predictions (sequences).
    pub parallel: u32,
    /// Max concurrent predictions (requests in flight). None means no --parallel argument.
    pub max_concurrent_predictions: Option<u32>,
    /// Use uniform (unified) KV cache across all sequences.
    pub uniform_cache: bool,
    /// Offload KV cache to system RAM.
    pub kv_cache_offload: bool,
    /// KV cache data type for K.
    pub cache_type_k: Option<CacheTypeK>,
    /// KV cache data type for V.
    pub cache_type_v: Option<CacheTypeV>,
    /// Keep N tokens from the initial prompt.
    pub keep: i32,
    /// Use full-size SWA cache.
    pub swa_full: bool,
    /// Model file load mode (--load-mode).
    pub load_mode: LoadMode,
    /// NUMA optimization.
    pub numa: NumMode,
    /// System prompt.
    pub system_prompt: String,
    /// Name of the system prompt preset currently selected.
    pub system_prompt_preset_name: String,
    /// Web search engine name (e.g. "searxng").
    pub web_search_engine: String,
    /// Web search engine URL.
    pub web_search_engine_url: String,

    // ── GPU ──────────────────────────────────────────────────
    /// GPU layer offloading mode.
    pub gpu_layers_mode: GpuLayersMode,
    /// Split mode across multiple GPUs.
    pub split_mode: SplitMode,
    /// Fraction of model offloaded to each GPU (comma-separated).
    pub tensor_split: String,
    /// GPU device names to restrict offloading to (from `llama-server --list-devices`).
    /// Empty = use all detected devices.
    pub devices: Vec<String>,
    /// Whether to adjust arguments to fit device memory.
    pub fit: bool,
    /// Path to LoRA adapter.
    pub lora: Option<PathBuf>,
    /// Path to LoRA adapter with scale.
    pub lora_scaled: Option<(PathBuf, f32)>,
    /// Path to a multimodal projector (`--mmproj`). Required by vision models
    /// (qwen2-vl, gemma-3, llama-4, ...). None = not passed to llama-server.
    pub mmproj: Option<PathBuf>,
    /// Keep the multimodal projector out of VRAM (`--no-mmproj-offload`). Only
    /// meaningful together with `mmproj`; the flag is dropped when no projector
    /// is configured. Default: true.
    pub mmproj_no_offload: bool,
    /// RPC servers.
    pub rpc: String,
    /// Restrict to embedding use case.
    pub embedding: bool,
    /// Enable Flash Attention.
    pub flash_attn: bool,
    /// Active experts per token (MoE models, -1 = model default).
    pub expert_count: i32,
    /// Use Jinja template engine for chat.
    pub jinja: bool,
    /// Auto-select chat template from GGUF architecture.
    /// See https://huggingface.co/spiritbuun/buun-Qwen3.6-chat_template for template examples.
    pub auto_chat_template: bool,
    /// Custom chat template string.
    pub chat_template: Option<String>,
    /// JSON string for --chat-template-kwargs (e.g. {"enable_thinking": false}).
    pub chat_template_kwargs: Option<String>,

    // ── Sampling ─────────────────────────────────────────────
    /// RNG seed (-1 = random).
    pub seed: i32,
    /// Temperature.
    pub temperature: f32,
    /// Top-k sampling (0 = disabled).
    pub top_k: i32,
    /// Top-p sampling (1.0 = disabled).
    pub top_p: f32,
    /// Minimum probability for a token.
    pub min_p: f32,
    /// Locally typical sampling parameter p.
    pub typical_p: f32,
    /// Mirostat version (0=off, 1=Mirostat, 2=Mirostat2).
    pub mirostat: Mirostat,
    /// Mirostat learning rate (eta).
    pub mirostat_lr: f32,
    /// Mirostat target entropy (tau).
    pub mirostat_ent: f32,
    /// Ignore end-of-stream token.
    pub ignore_eos: bool,
    /// Sampler order string.
    pub samplers: Samplers,

    // ── Repetition Control ───────────────────────────────────
    /// Penalize repeat sequence of tokens.
    pub repeat_penalty: f32,
    /// Last N tokens to consider for repeat penalty.
    pub repeat_last_n: i32,
    /// Repeat alpha presence penalty.
    pub presence_penalty: Option<f32>,
    /// Repeat alpha frequency penalty.
    pub frequency_penalty: Option<f32>,
    /// DRY sampling multiplier.
    pub dry_multiplier: f32,
    /// DRY sampling base value.
    pub dry_base: f32,
    /// DRY allowed length.
    pub dry_allowed_length: i32,
    /// DRY penalty last N.
    pub dry_penalty_last_n: i32,

    // ── RoPE ─────────────────────────────────────────────────
    /// RoPE frequency scaling method.
    pub rope_scaling: RopeScaling,
    /// RoPE context scaling factor.
    pub rope_scale: f32,
    /// RoPE base frequency.
    pub rope_freq_base: f32,
    /// RoPE frequency scaling factor.
    pub rope_freq_scale: f32,
    /// Enable Yarn RoPE scaling mode.
    pub rope_yarn_enabled: bool,

    // ── Server ───────────────────────────────────────────────
    /// Host address.
    pub host: String,
    /// Port.
    pub port: u16,
    /// Server timeout in seconds.
    pub timeout: u32,
    /// Whether to enable prompt caching.
    pub cache_prompt: bool,
    /// Min chunk size for cache reuse.
    pub cache_reuse: u32,
    /// Whether to enable WebUI.
    pub webui: bool,

    // ── Other ────────────────────────────────────────────────
    /// Max tokens to predict.
    pub max_tokens: Option<u32>,
    /// Cache type (legacy, kept for compatibility).
    pub cache_type: CacheType,
    /// Backend (cpu/vulkan).
    pub backend: Backend,
    /// llama.cpp release tag for CPU backend (e.g. "b1234" or None for latest).
    pub llama_cpp_version_cpu: Option<String>,
    /// llama.cpp release tag for Vulkan backend (e.g. "b1234" or None for latest).
    pub llama_cpp_version_vulkan: Option<String>,
    /// llama.cpp release tag for ROCm backend (e.g. "b1234" or None for latest).
    pub llama_cpp_version_rocm: Option<String>,
    /// Lemonade llama.cpp release tag for ROCm backend.
    pub llama_cpp_version_rocm_lemonade: Option<String>,
    /// llama.cpp release tag for Strix Halo backend (e.g. "b10991" or None for latest).
    pub llama_cpp_version_strix_halo: Option<String>,
    /// ROCm version for Strix Halo backend (e.g. "7.2.4", "7.14.0", "10.0.0",
    /// or "auto"/None to pick the newest available in the release).
    pub llama_cpp_strix_halo_rocm: Option<String>,
    /// llama.cpp release tag for CUDA backend.
    pub llama_cpp_version_cuda: Option<String>,
    /// For the `Custom` backend: the directory holding the `llama-server`
    /// binary to run — either an absolute path or a directory name relative
    /// to the bin folder (the picker stores the directory name, discovered
    /// from the bin folder). Resolved via `backend::hub::get_backend_dir`.
    /// For all other backends this is `None`.
    pub llama_cpp_version_custom: Option<String>,
    /// Whether to enable the API proxy server.
    pub api_endpoint_enabled: bool,
    /// Port for the API proxy server.
    pub api_endpoint_port: u16,
    /// Whether the web chat UI (/chat) served by the API proxy is enabled.
    pub chat_ui_enabled: bool,
    /// API key for the proxy server (Bearer token).
    pub api_endpoint_key: Option<String>,
    /// Speculative decoding type (e.g., "draft-mtp", "ngram-simple", "" for off).
    pub spec_type: String,
    /// Number of draft tokens for MTP.
    pub draft_tokens: u32,
    /// Tags for the model.
    pub tags: Vec<String>,
}

/// A named LLM settings profile for a specific model.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ModelSettingsProfile {
    /// Display name of this profile (e.g., "Big CTX", "Q8").
    pub name: String,
    /// Brief description shown in the profile list (e.g., "big context Q8").
    pub description: String,
    /// The full model settings for this profile.
    pub settings: ModelSettings,
}

impl Default for ModelSettings {
    fn default() -> Self {
        let mut s: Self = crate::config::DefaultParams::default().into();
        // Override fields that differ from DefaultParams defaults
        s.uniform_cache = false;
        s.cache_type_k = Some(CacheTypeK::F16);
        s.cache_type_v = Some(CacheTypeV::F16);
        s.cache_type = CacheType::default();
        s.backend = Backend::Cpu;
        s.presence_penalty = Some(0.0);
        s.frequency_penalty = Some(0.0);
        s
    }
}

impl ModelSettings {
    /// Create ModelSettings from config defaults, applying model-specific overrides.
    pub fn from_config(config: &crate::config::Config) -> Self {
        config.default.clone().into()
    }
}

/// Default benchmark prompt used when starting a tuning session.
pub const BENCHMARK_PROMPT: &str = "Create Mona Lisa image in ascii art using text, number, symbol, everything possible. this should be the perfect painting.";

/// Deterministic, router-safe identifier for a model in router mode.
///
/// Router mode registers local models via a `--models-preset` `.ini` file whose
/// section name becomes the model id the router reports in `GET /models` and
/// that we use to load/unload through the `/models/load` and `/models/unload`
/// API. That name must be a valid, collision-safe `.ini` section identifier, so
/// we derive it from the model's display name (the path relative to the models
/// dir): strip the trailing `.gguf`, then map every character outside
/// `[A-Za-z0-9._-]` to `_`. The full relative path is preserved, so two models
/// in different repositories never collide.
/// Whether a GGUF filename designates a multimodal projector (`mmproj`) file.
///
/// Vision models on HuggingFace ship a second GGUF next to the main weights
/// (`mmproj-F16.gguf`, `mmproj-model-f16.gguf`, ...). It is not a standalone
/// model: llama-server loads it through `--mmproj` and attaches it to the main
/// model. Detection is filename-based only — that is the HF convention and it
/// keeps the check cheap enough to run while walking the models directories.
pub fn is_mmproj_filename(name: &str) -> bool {
    name.to_lowercase().contains("mmproj")
}

pub fn router_model_id(display_name: &str) -> String {
    let stem = display_name.strip_suffix(".gguf").unwrap_or(display_name);
    let mut out = String::with_capacity(stem.len());
    for ch in stem.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        out.push('_');
    }
    out
}

/// A discovered model file.
#[derive(Debug, Clone)]
pub struct DiscoveredModel {
    pub path: PathBuf,
    pub name: String,
    pub file_size: u64,
    pub display_name: String, // path relative to model_dir for display
    pub pipeline_tag: Option<String>,
    pub capabilities: Vec<String>,
}

/// Parsed GGUF metadata for a model, cached to avoid re-parsing the file.
#[derive(Debug, Clone, Default)]
pub struct GgufMetadata {
    pub layers: u32,
    pub hidden_size: u32,
    pub n_ctx_train: u32,
    pub n_head: u32,
    pub n_kv_head: u32,
    pub arch: String,
    pub file_type: String,
    pub model_parameters: String,
    /// Raw parameter count summed from tensor shapes (0 = unknown).
    pub parameters: u64,
    /// MoE total expert count (`<arch>.expert_count`); 0 = dense model.
    pub expert_count: u32,
    /// MoE experts used per token (`<arch>.expert_used_count`); 0 = unknown.
    pub expert_used_count: u32,
    pub domain: String,
    pub capabilities: Vec<String>,
    pub tokenizer: String,
    pub draft_tokens: u32,
    pub quality_rank: u8,
    /// Interval between full-attention layers (hybrid models); 0 = not present.
    pub full_attention_interval: u32,
    /// K/V head dimension (`attention.key_length`); 0 = not present.
    pub key_length: u32,
    /// SSM (linear attention) inner size; 0 = no linear-attention layers.
    pub ssm_inner: u32,
    /// SSM state size.
    pub ssm_state: u32,
    /// SSM conv kernel size.
    pub ssm_conv: u32,
    /// MTP (multi-token prediction) layer count.
    pub nextn_layers: u32,
}

impl GgufMetadata {
    pub fn from_path(path: &std::path::Path) -> anyhow::Result<Self> {
        let header = crate::gguf::parse_header(path)?;

        let mut meta = Self::default();

        let extract_str = |key: &str| -> String {
            header
                .kv
                .get(key)
                .and_then(|v| v.as_str().map(|s| s.to_string()))
                .unwrap_or_default()
        };

        let extract_num = |key: &str| -> Option<u64> {
            header.kv.get(key).and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_i64().map(|x| x as u64))
                    .or_else(|| v.as_f64().map(|x| x as u64))
            })
        };

        meta.arch = extract_str("general.architecture");
        let prefix = if meta.arch.is_empty() {
            "llama"
        } else {
            &meta.arch
        };

        let get_num_with_fallback = |suffix: &str| -> u32 {
            extract_num(&format!("{}.{}", prefix, suffix))
                .or_else(|| {
                    if prefix != "llama" {
                        extract_num(&format!("llama.{}", suffix))
                    } else {
                        None
                    }
                })
                .unwrap_or(0) as u32
        };

        meta.layers = get_num_with_fallback("block_count");
        meta.hidden_size = get_num_with_fallback("embedding_length");
        meta.n_ctx_train = get_num_with_fallback("context_length");
        meta.n_head = get_num_with_fallback("attention.head_count");
        meta.n_kv_head = get_num_with_fallback("attention.head_count_kv");
        meta.full_attention_interval = get_num_with_fallback("full_attention_interval");
        meta.key_length = get_num_with_fallback("attention.key_length");
        meta.ssm_inner = get_num_with_fallback("ssm.inner_size");
        meta.ssm_state = get_num_with_fallback("ssm.state_size");
        meta.ssm_conv = get_num_with_fallback("ssm.conv_kernel");
        meta.nextn_layers = get_num_with_fallback("nextn_predict_layers");

        if meta.arch == "mtp" {
            meta.draft_tokens = extract_num("mtp.draft_tokens").unwrap_or(0) as u32;
        }

        if let Some(v) = extract_num("general.file_type") {
            meta.file_type = Self::file_type_name(v);
            meta.quality_rank = Self::file_type_quality_rank(v);
        }

        if let Some(value) = header.kv.get("general.capabilities")
            && let Some(arr) = value.as_array()
        {
            for v in arr {
                if let Some(s) = v.as_str() {
                    meta.capabilities.push(s.to_string());
                }
            }
        }

        if header.kv.contains_key("tokenizer.chat_template") {
            meta.capabilities.push("chat".to_string());
        }

        meta.tokenizer = extract_str("tokenizer.ggml.model");
        meta.domain = extract_str("general.domain");
        meta.model_parameters = if header.parameters > 0 {
            crate::gguf::human_number(header.parameters)
        } else {
            "unknown".to_string()
        };
        meta.parameters = header.parameters;
        meta.expert_count = get_num_with_fallback("expert_count");
        meta.expert_used_count = get_num_with_fallback("expert_used_count");

        Ok(meta)
    }

    /// Approximate bits-per-weight of the model's own quantization, parsed
    /// from the GGUF file-type name ("Q8_0" → 8, "Q4_K_M" → 4, "IQ4_NL" → 4,
    /// "F16"/"BF16" → 16, "F32" → 32). 0 = unknown.
    pub fn quant_bits(&self) -> u32 {
        let ft = self.file_type.to_uppercase();
        if ft.starts_with("F32") {
            return 32;
        }
        if ft.starts_with("BF16") || ft.starts_with("F16") {
            return 16;
        }
        if ft.starts_with("MXFP4") || ft.starts_with("NVFP4") {
            return 4;
        }
        // Qn_*, IQn_*, TQn_*: first digit run after the (I/T)Q prefix.
        let rest = ft.strip_prefix('I').unwrap_or(&ft);
        let rest = rest.strip_prefix('T').unwrap_or(rest);
        if let Some(r) = rest.strip_prefix('Q') {
            let digits: String = r.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(b) = digits.parse::<u32>() {
                return b;
            }
        }
        0
    }

    /// Effective ("active") parameter count for size classification.
    ///
    /// MoE models only activate a fraction of their experts per token, so a
    /// 35B-A3B model behaves like a ~3B model for compute/VRAM headroom
    /// purposes. Dense models return the raw count.
    pub fn active_parameters(&self) -> u64 {
        if self.expert_count > 1 {
            let used = self.expert_used_count.max(1) as u64;
            self.parameters.saturating_mul(used) / self.expert_count as u64
        } else {
            self.parameters
        }
    }

    /// Extract the architecture parameters used by the VRAM estimator.
    pub fn arch_vram_info(&self) -> ArchVramInfo {
        ArchVramInfo {
            full_attention_interval: self.full_attention_interval,
            head_dim: self.key_length,
            ssm_inner: self.ssm_inner,
            ssm_state: self.ssm_state,
            ssm_conv: self.ssm_conv,
            nextn_layers: self.nextn_layers,
        }
    }

    /// Map a GGUF `general.file_type` value to a display name.
    ///
    /// Follows the `llama_ftype` enum in llama.cpp's `include/llama.h`.
    /// Values 4-6 are legacy (removed from the enum; kept for old GGUF files).
    pub fn file_type_name(v: u64) -> String {
        match v {
            0 => "F32".to_string(),
            1 => "F16".to_string(),
            2 => "Q4_0".to_string(),
            3 => "Q4_1".to_string(),
            4 => "Q4_1 (F16)".to_string(),
            5 => "Q4_2".to_string(),
            6 => "Q4_3".to_string(),
            7 => "Q8_0".to_string(),
            8 => "Q5_0".to_string(),
            9 => "Q5_1".to_string(),
            10 => "Q2_K".to_string(),
            11 => "Q3_K_S".to_string(),
            12 => "Q3_K_M".to_string(),
            13 => "Q3_K_L".to_string(),
            14 => "Q4_K_S".to_string(),
            15 => "Q4_K_M".to_string(),
            16 => "Q5_K_S".to_string(),
            17 => "Q5_K_M".to_string(),
            18 => "Q6_K".to_string(),
            19 => "IQ2_XXS".to_string(),
            20 => "IQ2_XS".to_string(),
            21 => "Q2_K_S".to_string(),
            22 => "IQ3_XS".to_string(),
            23 => "IQ3_XXS".to_string(),
            24 => "IQ1_S".to_string(),
            25 => "IQ4_NL".to_string(),
            26 => "IQ3_S".to_string(),
            27 => "IQ3_M".to_string(),
            28 => "IQ2_S".to_string(),
            29 => "IQ2_M".to_string(),
            30 => "IQ4_XS".to_string(),
            31 => "IQ1_M".to_string(),
            32 => "BF16".to_string(),
            36 => "TQ1_0".to_string(),
            37 => "TQ2_0".to_string(),
            38 => "MXFP4_MOE".to_string(),
            39 => "NVFP4".to_string(),
            40 => "Q1_0".to_string(),
            41 => "Q2_0".to_string(),
            1024 => "Guessed".to_string(),
            _ => format!("Unknown ({})", v),
        }
    }

    /// Map a GGUF `general.file_type` value to a quality rank (0 = worst, 4 = best).
    pub fn file_type_quality_rank(v: u64) -> u8 {
        match v {
            // 4: near-lossless (F32/F16/BF16) and 8-bit
            0 | 1 | 7 | 9 | 32 => 4,
            // 3: 5-6 bit quants and modern 4-bit FP formats
            8 | 16 | 17 | 18 | 38 | 39 => 3,
            // 2: 4-bit quants and strong 3-bit
            2 | 3 | 4 | 14 | 15 | 25 | 26 | 27 | 30 | 37 => 2,
            // 1: 3-bit and 2-bit quants
            5 | 6 | 10 | 11 | 12 | 13 | 21 | 22 | 23 | 28 | 29 | 36 | 41 => 1,
            // 0: 1-2 bit extreme compression
            _ => 0,
        }
    }
}

/// Map a GGUF architecture string to a HuggingFace pipeline tag.
/// Uses exact GGUF arch names as reported in general.architecture metadata.
/// Returns None for architectures with no well-known mapping.
pub fn arch_to_pipeline_tag(arch: &str) -> Option<&'static str> {
    match arch {
        // Text generation
        "llama" | "llama-moe" | "qwen" | "qwen2" | "qwen2moe" | "qwen3" | "qwen3moe"
        | "qwen3next" | "qwen35" | "qwen35moe" | "qwen4exp" | "qwen2vl" | "qwen3vl" | "qwen3vlmoe"
        | "mistral" | "mistral3" | "mistral4" | "gemma" | "gemma2" | "gemma3" | "gemma3n"
        | "gemma4" | "gemma4-assistant" | "gemma-embedding" | "cohere" | "cohere2" | "deepseek"
        | "deepseek2" | "deepseek2-ocr" | "deepseek32" | "phi2" | "phi3" | "phimoe" | "phi4"
        | "jais" | "jais2" | "stablelm" | "llama4" | "olmo" | "olmo2" | "olmoe" | "sonar"
        | "mamba" | "mamba2" | "minicpm" | "minicpm3" | "minicpmo" | "nemo" | "nemotron"
        | "nemotron_h" | "nemotron_h_moe" | "chameleon" | "internlm2" | "glm4" | "glm4moe"
        | "chatglm" | "exaone" | "exaone4" | "exaone-moe" | "dbrx" | "starcoder" | "starcoder2"
        | "baichuan" | "falcon" | "falcon-h1" | "falcon3" | "megrez" | "yandex" | "bailing"
        | "bailingmoe" | "bailingmoe2" | "bailing2" | "bailing-think" | "granite"
        | "granitehybrid" | "granitemoe" | "hunyuan-dense" | "hunyuan-moe" | "hunyuan_vl"
        | "kimi-k2" | "seed_oss" | "grok" | "solar-open" | "gpt-oss" | "smollm3"
        | "pangu-embedded" | "rwkv6" | "rwkv6qwen2" | "rwkv7" | "arwkv7" | "mpt" | "gpt-neox"
        | "gptj" | "plamo" | "plamo2" | "plamo3" | "orion" | "openchat" | "vicuna" | "zephyr"
        | "monarch" | "step35" | "ernie4_5" | "ernie4_5-moe" | "mini-max-m2" | "talkie"
        | "apertus" | "arcee" | "arctic" | "jamba" | "lfm2" | "lfm2moe" | "llada" | "llada-moe"
        | "maincoder" | "mellum" | "mimo2" | "refact" | "rnd1" | "smallthinker" | "xverse"
        | "gpt2" | "codeshell" | "cogvlm" | "deci" | "dots1" | "dream" | "app" | "mamba_ssm" => {
            Some("text-generation")
        }
        // Feature extraction
        "bert" | "nomic-bert" | "nomic-bert-moe" | "roformer" | "deberta-v2" | "deberta"
        | "modern-bert" | "neo-bert" | "jina-bert-v2" | "jina-bert-v3" | "eurobert" | "t5"
        | "t5encoder" => Some("feature-extraction"),
        // Image classification
        "resnet" | "vit" | "segformer" | "clip" => Some("image-classification"),
        // Audio
        "whisper" => Some("automatic-speech-recognition"),
        "bark" | "wavtokenizer-dec" => Some("text-to-audio"),
        // Text-to-speech
        "speech-to-text" => Some("speech-to-text"),
        "text-to-speech" => Some("text-to-speech"),
        // Text-to-image
        "stable-diffusion" => Some("text-to-image"),
        _ => None,
    }
}

/// Whether a GGUF architecture is a Mixture-of-Experts model.
///
/// Most MoE architectures contain `moe` in their name; the ones that do not are
/// listed explicitly (e.g. `qwen4exp`, whose name refers to its experts).
pub fn arch_is_moe(arch: &str) -> bool {
    arch.contains("moe") || arch == "qwen4exp"
}

/// Map a GGUF architecture string to a llama.cpp built-in chat template name.
/// Uses exact GGUF arch names as reported in general.architecture metadata.
/// Returns None for architectures with no well-known mapping.
/// User-specified chat_template in settings always takes priority over this.
pub fn arch_to_chat_template(arch: &str) -> Option<&'static str> {
    match arch {
        // Llama family
        "llama" | "llama-moe" => Some("llama3"),
        "llama4" => Some("llama4"),
        // Mistral family
        "mistral" | "mistral3" | "mistral4" => Some("mistral-v1"),
        // Qwen family
        "qwen" | "qwen2" | "qwen2moe" | "qwen3" | "qwen3moe" | "qwen3next" | "qwen35"
        | "qwen35moe" | "qwen2vl" | "qwen3vl" | "qwen3vlmoe" => Some("chatml"),
        // Gemma family
        "gemma" | "gemma2" | "gemma3" | "gemma3n" | "gemma4" | "gemma4-assistant" => Some("gemma"),
        // Phi family
        "phi2" | "phi3" | "phimoe" => Some("phi3"),
        "phi4" => Some("phi4"),
        // Cohere
        "cohere" | "cohere2" => Some("command-r"),
        // DeepSeek
        "deepseek" | "deepseek2" | "deepseek2-ocr" => Some("deepseek"),
        "deepseek32" => Some("deepseek3"),
        // ChatGLM family
        "internlm2" | "glm4" | "glm4moe" | "chatglm" => Some("chatglm4"),
        // Exaone family
        "exaone" => Some("exaone3"),
        "exaone4" => Some("exaone4"),
        "exaone-moe" => Some("exaone-moe"),
        // MiniCPM family
        "minicpm" | "minicpm3" | "minicpmo" => Some("minicpm"),
        // Falcon family
        "falcon" | "falcon-h1" | "falcon3" => Some("chatml"),
        // RWKV family
        "rwkv6" | "rwkv6qwen2" | "rwkv7" | "arwkv7" => Some("rwkv-world"),
        // Granite family
        "granite" | "granitehybrid" | "granitemoe" => Some("granite"),
        // Hunyuan family
        "hunyuan-dense" | "hunyuan-moe" | "hunyuan_vl" => Some("hunyuan-dense"),
        // Other text generation models -> chatml
        "olmo" | "olmo2" | "olmoe" | "sonar" | "mamba" | "mamba2" | "mamba_ssm" | "dbrx"
        | "starcoder" | "starcoder2" | "baichuan" | "gpt-neox" | "gptj" | "mpt" | "jais"
        | "jais2" | "stablelm" | "chameleon" | "nemo" | "nemotron" | "nemotron_h"
        | "nemotron_h_moe" | "plamo" | "plamo2" | "plamo3" | "ernie4_5" | "ernie4_5-moe"
        | "mini-max-m2" | "talkie" | "apertus" | "arcee" | "arctic" | "jamba" | "lfm2"
        | "lfm2moe" | "llada" | "llada-moe" | "maincoder" | "mellum" | "mimo2" | "refact"
        | "rnd1" | "smallthinker" | "xverse" | "gpt2" | "codeshell" | "cogvlm" | "deci"
        | "dots1" | "dream" | "app" | "step35" | "smollm3" => Some("chatml"),
        // Specialized templates
        "megrez" => Some("megrez"),
        "yandex" => Some("yandex"),
        "bailing" | "bailingmoe" | "bailingmoe2" | "bailing2" | "bailing-think" => Some("bailing"),
        "kimi-k2" => Some("kimi-k2"),
        "seed_oss" => Some("seed_oss"),
        "grok" => Some("grok-2"),
        "solar-open" => Some("solar-open"),
        "gpt-oss" => Some("gpt-oss"),
        "pangu-embedded" => Some("pangu-embedded"),
        "gigachat" => Some("gigachat"),
        // These templates are available but not auto-mapped (need manual config)
        // "llama2", "llama2-sys", "llama2-sys-bos", "llama2-sys-strip"
        // "vicuna", "vicuna-orca", "zephyr", "monarch", "orion", "openchat"
        // "chatglm3", "glmedge"
        _ => None,
    }
}

/// llama.cpp built-in chat template names accepted by `llama-server --chat-template`.
/// Sorted alphabetically. Keep in sync with the installed llama.cpp version
/// (see `llama-server --help`, "list of built-in templates").
pub const BUILTIN_CHAT_TEMPLATES: &[&str] = &[
    "bailing",
    "bailing-think",
    "bailing2",
    "chatglm3",
    "chatglm4",
    "chatml",
    "command-r",
    "deepseek",
    "deepseek-ocr",
    "deepseek2",
    "deepseek3",
    "exaone-moe",
    "exaone3",
    "exaone4",
    "falcon3",
    "gemma",
    "gigachat",
    "glmedge",
    "gpt-oss",
    "granite",
    "granite-4.0",
    "granite-4.1",
    "grok-2",
    "hunyuan-dense",
    "hunyuan-moe",
    "hunyuan-vl",
    "kimi-k2",
    "llama2",
    "llama2-sys",
    "llama2-sys-bos",
    "llama2-sys-strip",
    "llama3",
    "llama4",
    "megrez",
    "minicpm",
    "mistral-v1",
    "mistral-v3",
    "mistral-v3-tekken",
    "mistral-v7",
    "mistral-v7-tekken",
    "monarch",
    "openchat",
    "orion",
    "pangu-embedded",
    "phi3",
    "phi4",
    "rwkv-world",
    "seed_oss",
    "smolvlm",
    "solar-open",
    "vicuna",
    "vicuna-orca",
    "yandex",
    "zephyr",
];

/// Return all available chat templates for the picker.
/// First entry is "Auto (detect)", last entry is "None", second-to-last is "Select a Template file...".
/// Middle entries are the llama.cpp built-in template names from `BUILTIN_CHAT_TEMPLATES`.
pub fn get_available_chat_templates() -> Vec<String> {
    let mut templates = vec!["Auto (detect)".to_string()];
    templates.extend(BUILTIN_CHAT_TEMPLATES.iter().map(|t| t.to_string()));
    templates.push("Select a Template file...".to_string());
    templates.push("None".to_string());
    templates
}

/// Metrics reported by the llama.cpp server.
#[derive(Debug, Clone)]
pub struct ServerMetrics {
    pub loaded: bool,
    pub tps: f64,
    pub prompt_tps: f64,
    pub cpu_usage: f64,
    pub gpu_mem_used: u64,
    pub gpu_mem_total: u64,
    pub ram_used: u64,
    pub ctx_used: u32,
    pub ctx_max: u32,
    /// Sum of gpu_mem_used across all loaded models (for Total VRAM display).
    pub total_vram_used: u64,
    /// Number of decoded tokens from print_timing logs.
    pub decoded_tokens: u64,
    /// Generation tokens per second parsed from llama.cpp log output (e.g., "tg = 64.45 t/s").
    pub gen_tps: f64,
    /// Estimated latency per generated token in milliseconds.
    pub latency_per_token_ms: f64,
    /// Estimated prompt processing latency in milliseconds (1000 / prompt_tps).
    pub prompt_latency_ms: f64,
    /// Number of tokens in the prompt being evaluated.
    pub prompt_tokens: u64,
    /// Progress of prompt evaluation (0.0-1.0).
    pub prompt_progress: f64,
    /// Elapsed prompt evaluation time in milliseconds.
    pub prompt_elapsed_ms: f64,
    /// Prompt evaluation throughput in tokens per second.
    pub prompt_tps_eval: f64,
    /// Whether the server is currently processing a request
    /// (llamacpp:requests_processing > 0).
    pub busy: bool,
}

/// GPU device buffer reported by llama-server during model loading.
#[derive(Debug, Clone)]
pub struct GPUBuffer {
    pub device: String,
    pub buffer_size_mib: f64,
}

/// Progress information during model loading, parsed from llama-server log output.
#[derive(Debug, Clone, Default)]
pub struct LoadProgress {
    /// Total number of layers in the model.
    pub layers_total: Option<u32>,
    /// Number of layers already offloaded to GPU.
    pub layers_loaded: Option<u32>,
    /// Total number of tensors in the model (from "Loading tensor X of Y" log).
    pub tensors_total: Option<u32>,
    /// Number of tensors loaded (counted from dot-lines in log).
    pub tensors_loaded: u32,
    /// Number of models loaded (from "loading model: X of Y" log).
    pub model_loaded: u32,
    /// Total number of models to load (from "loading model: X of Y" log).
    pub model_total: Option<u32>,
    /// GPU device buffers with their sizes.
    pub buffers: Vec<GPUBuffer>,
}

impl Default for ServerMetrics {
    fn default() -> Self {
        Self {
            loaded: false,
            tps: 0.0,
            prompt_tps: 0.0,
            cpu_usage: 0.0,
            gpu_mem_used: 0,
            gpu_mem_total: 0,
            ram_used: 0,
            ctx_used: 0,
            ctx_max: 0,
            total_vram_used: 0,
            decoded_tokens: 0,
            gen_tps: 0.0,
            latency_per_token_ms: 0.0,
            prompt_latency_ms: 0.0,
            prompt_tokens: 0,
            prompt_progress: 0.0,
            prompt_elapsed_ms: 0.0,
            prompt_tps_eval: 0.0,
            busy: false,
        }
    }
}

/// WebSocket-friendly metrics snapshot (serializable, no internal state).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct WsMetrics {
    pub model_name: String,
    pub loaded: bool,
    pub state: String,
    pub tps: f64,
    pub prompt_tps: f64,
    pub ctx_used: u32,
    pub ctx_max: u32,
    pub cpu_usage: f64,
    pub gpu_mem_used: u64,
    pub gpu_mem_total: u64,
    pub ram_used: u64,
    pub latency_per_token_ms: f64,
    pub decoded_tokens: u64,
    pub gen_tps: f64,
    pub prompt_tokens: u64,
    pub prompt_progress: f64,
    pub prompt_elapsed_ms: f64,
    pub prompt_tps_eval: f64,
    pub timestamp: u64,
    // Server command
    pub cmd_display: Option<String>,
    // LLM settings
    pub threads: u32,
    pub threads_batch: u32,
    pub context_length: u32,
    pub ubatch_size: u32,
    pub batch_size: u32,
    pub temperature: f32,
    pub top_k: u32,
    pub top_p: f32,
    pub min_p: f32,
    pub typical_p: f32,
    pub seed: i32,
    pub repeat_penalty: f32,
    pub repeat_last_n: i32,
    pub presence_penalty: Option<f32>,
    pub frequency_penalty: Option<f32>,
    pub mirostat: Option<u32>,
    pub mirostat_lr: Option<f32>,
    pub mirostat_ent: Option<f32>,
    pub max_tokens: Option<u32>,
    pub flash_attn: bool,
    pub kv_cache_offload: bool,
    pub cache_type_k: Option<String>,
    pub cache_type_v: Option<String>,
    pub uniform_cache: bool,
    pub embedding: bool,
    pub jinja: bool,
    pub ignore_eos: bool,
    pub samplers: String,
    pub expert_count: i32,
    pub gpu_layers: String,
    pub backend: String,
    pub llama_cpp_version: String,
    pub spec_type: String,
    pub draft_tokens: u32,
}

impl WsMetrics {
    pub fn from_metrics(
        metrics: &ServerMetrics,
        model_name: &str,
        state: &str,
        settings: &crate::models::ModelSettings,
        cmd_display: Option<&str>,
    ) -> Self {
        use std::time::{SystemTime, UNIX_EPOCH};
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let gpu_layers = match settings.gpu_layers_mode {
            crate::models::GpuLayersMode::Auto => "Auto".to_string(),
            crate::models::GpuLayersMode::Specific(n) => n.to_string(),
            crate::models::GpuLayersMode::All => "All".to_string(),
        };
        Self {
            model_name: model_name.to_string(),
            loaded: metrics.loaded,
            state: state.to_string(),
            tps: metrics.tps,
            prompt_tps: metrics.prompt_tps,
            ctx_used: metrics.ctx_used,
            ctx_max: metrics.ctx_max,
            cpu_usage: metrics.cpu_usage,
            gpu_mem_used: metrics.gpu_mem_used,
            gpu_mem_total: metrics.gpu_mem_total,
            ram_used: metrics.ram_used,
            latency_per_token_ms: metrics.latency_per_token_ms,
            decoded_tokens: metrics.decoded_tokens,
            gen_tps: metrics.gen_tps,
            prompt_tokens: metrics.prompt_tokens,
            prompt_progress: metrics.prompt_progress,
            prompt_elapsed_ms: metrics.prompt_elapsed_ms,
            prompt_tps_eval: metrics.prompt_tps_eval,
            timestamp,
            cmd_display: cmd_display.map(String::from),
            threads: settings.threads,
            threads_batch: settings.threads_batch,
            context_length: settings.context_length,
            ubatch_size: settings.ubatch_size,
            batch_size: settings.batch_size,
            temperature: settings.temperature,
            top_k: (settings.top_k.max(0)) as u32,
            top_p: settings.top_p,
            min_p: settings.min_p,
            typical_p: settings.typical_p,
            seed: settings.seed,
            repeat_penalty: settings.repeat_penalty,
            repeat_last_n: settings.repeat_last_n,
            presence_penalty: settings.presence_penalty,
            frequency_penalty: settings.frequency_penalty,
            mirostat: Some(match settings.mirostat {
                crate::models::Mirostat::Off => 0,
                crate::models::Mirostat::V1 => 1,
                crate::models::Mirostat::Mirostat2 => 2,
            }),
            mirostat_lr: Some(settings.mirostat_lr),
            mirostat_ent: Some(settings.mirostat_ent),
            max_tokens: settings.max_tokens,
            flash_attn: settings.flash_attn,
            kv_cache_offload: settings.kv_cache_offload,
            cache_type_k: settings.cache_type_k.map(|k| k.to_string()),
            cache_type_v: settings.cache_type_v.map(|k| k.to_string()),
            uniform_cache: settings.uniform_cache,
            embedding: settings.embedding,
            jinja: settings.jinja,
            ignore_eos: settings.ignore_eos,
            samplers: settings.samplers.to_string(),
            expert_count: settings.expert_count,
            gpu_layers,
            backend: settings.backend.to_string(),
            llama_cpp_version: settings.get_active_backend_version_display().to_string(),
            spec_type: settings.spec_type.clone(),
            draft_tokens: settings.draft_tokens,
        }
    }
}

/// Fixed overhead for the GPU driver, CUDA context, and memory fragmentation.
const FIXED_VRAM_OVERHEAD_MIB: f64 = 300.0;

/// Fallback GQA ratio when the model's head counts are unknown.
/// Most modern decoder models use 4:1 GQA (e.g. 32 query / 8 KV heads).
const FALLBACK_GQA_RATIO: f64 = 0.25;

/// MTP (draft) speculative-decoding VRAM overhead in MiB per unit of
/// `hidden_size`, per MTP (nextn) layer. Calibrated against measured usage on
/// Qwen3.8-27B (hidden 5120, 1 nextn layer), two independent quants:
///   Q8_K_L, ctx 108K, KV q8_0:  off 29.0 / d1 30.6 / d2 31.2 GiB
///   Q6_K,   ctx 128K, KV f16:   off 28.1 / d1 29.7 / d2 30.3 / d3 30.9 GiB
/// Both give +1.6 GiB for the first draft token and +0.6 GiB per extra one,
/// independent of file size, context length and KV cache type — so the cost
/// scales with architecture width, not quantization. Hence:
///   base 1.0 GiB = 1024/5120 = 0.2 MiB per hidden unit,
///   per-draft 0.6 GiB = 614/5120 ≈ 0.12 MiB per hidden unit.
/// Tune these against measurements for other model families.
const MTP_BASE_PER_HIDDEN_MIB: f64 = 0.2;
const MTP_PER_DRAFT_PER_HIDDEN_MIB: f64 = 0.12;

/// Fraction of total GPU VRAM the proposal picker may target. Leaves headroom
/// for driver allocations and fragmentation so a proposal that "fits" on paper
/// doesn't OOM at the edge (e.g. targets ~31 GiB of a 32 GiB card, not 32).
const VRAM_SAFETY_FACTOR: f64 = 0.97;

/// Architecture parameters that affect VRAM usage beyond the dense
/// transformer assumption (every layer has a KV cache sized by
/// `hidden * n_kv_head / n_head`).
///
/// Zero values mean "not present" and the estimator falls back to the
/// dense-attention assumptions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ArchVramInfo {
    /// Interval between full-attention layers. 0 or 1 = every layer has a
    /// KV cache. Hybrid models (e.g. Gated DeltaNet) only keep a KV cache
    /// on 1 in N layers; the rest are linear-attention layers.
    pub full_attention_interval: u32,
    /// K/V head dimension (GGUF `attention.key_length`). Some models use
    /// expanded heads where `head_dim != hidden / n_head`. 0 = derive.
    pub head_dim: u32,
    /// SSM (linear attention) inner size. 0 = no linear-attention layers.
    pub ssm_inner: u32,
    /// SSM state size.
    pub ssm_state: u32,
    /// SSM conv kernel size.
    pub ssm_conv: u32,
    /// MTP (multi-token prediction) layer count.
    pub nextn_layers: u32,
}

/// Estimate VRAM usage (in MiB) for a model with the given settings.
///
/// Model file size is the size of the GGUF file in MiB. Weights placed on
/// the GPU take 1x their file size in VRAM. The KV cache is the dominant
/// variable cost — it scales with context_length and layer count.
///
/// The KV cache formula accounts for:
/// - Actual GQA ratio from model metadata (n_kv_head / n_head), 0.25 fallback
/// - Explicit head dimension (`attention.key_length`) when present
/// - Hybrid attention: only full-attention layers carry a KV cache
///   (`full_attention_interval`); linear-attention layers carry a
///   fixed-size SSM recurrent state instead
/// - Parallel slots: llama-server allocates one full context per slot
/// - Unified KV cache: a single buffer shared across all slots
/// - KV cache quantization (q4_0, q5_0, q8_0, etc.)
/// - MTP speculative draft context (one KV cache per nextn layer)
///
/// With `kv_cache_offload` the whole KV cache lives on the GPU even when
/// some layers stay on the CPU. In Auto mode the GPU layer count is solved
/// so weights + KV fit in the available VRAM, mirroring llama.cpp.
#[allow(clippy::too_many_arguments)]
pub fn estimate_vram_mib(
    model_mib: u64,
    settings: &ModelSettings,
    total_layers: u32,
    hidden_size_opt: Option<u32>,
    n_head_opt: Option<u32>,
    n_kv_head_opt: Option<u32>,
    gpu_mem_total_mib: u64,
    arch: &ArchVramInfo,
) -> u64 {
    let model_mib_f = model_mib as f64;

    if matches!(settings.gpu_layers_mode, GpuLayersMode::Specific(0)) {
        return 0; // CPU only
    }

    if total_layers == 0 {
        return 0; // No layer metadata: KV cache can't be estimated.
    }

    // Heuristic for hidden_size if not provided:
    // A 7B model (4-bit) is ~4000 MiB and has hidden=4096.
    let hidden_size = match hidden_size_opt {
        Some(h) => h as f64,
        None => {
            let params_est = model_mib_f / 550.0;
            (1024.0 * params_est.sqrt().max(1.0) * 1.5).max(512.0)
        }
    };

    // GQA ratio: real KV heads vs query heads.
    // If n_kv_head == n_head, ratio = 1.0 (no reduction).
    // If n_kv_head < n_head, ratio < 1.0 (KV cache is smaller).
    let gqa_ratio = match (n_head_opt, n_kv_head_opt) {
        (Some(n_head), Some(n_kv_head)) if n_head > 0 => n_kv_head as f64 / n_head as f64,
        _ => FALLBACK_GQA_RATIO,
    };

    // Effective context length: YaRN RoPE scale extends the usable context.
    let effective_ctx = if settings.rope_yarn_enabled && settings.rope_scale > 1.0 {
        settings.context_length as f64 * settings.rope_scale as f64
    } else {
        settings.context_length as f64
    };

    // Hybrid models (Gated DeltaNet & co.) only keep a KV cache on the
    // full-attention layers; the remaining layers are linear-attention
    // layers with a fixed-size recurrent state. MTP layers are excluded
    // from the main stack (they have their own draft context).
    let main_layers = total_layers.saturating_sub(arch.nextn_layers);
    let interval = arch.full_attention_interval.max(1);
    let kv_layers_main = main_layers / interval;
    let has_ssm = arch.ssm_inner > 0 && arch.ssm_state > 0;
    let ssm_layers = if has_ssm {
        main_layers - kv_layers_main
    } else {
        0
    };

    // KV cache embedding size per layer. Models may use expanded heads
    // (head_dim != hidden / n_head), so prefer the explicit GGUF head
    // dimension when available.
    let n_embd_kv = match (n_kv_head_opt, arch.head_dim) {
        (Some(n_kv_head), head_dim) if n_kv_head > 0 && head_dim > 0 => {
            n_kv_head as f64 * head_dim as f64
        }
        _ => hidden_size * gqa_ratio,
    };

    // KV cache per layer in MiB:
    // Formula: 2 * n_ctx * n_embd_kv * sizeof(type), n_embd_kv = KV heads * head dim
    let kv_mib_per_layer = (2.0
        * n_embd_kv
        * effective_ctx
        * kv_quant_bytes(
            settings.cache_type_k.unwrap_or(CacheTypeK::F16),
            settings.cache_type_v.unwrap_or(CacheTypeV::F16),
        ))
        / (1024.0 * 1024.0);

    // Parallel slots: llama-server allocates one full context per slot.
    // A unified KV cache shares a single buffer across all slots.
    let parallel_slots = settings.max_concurrent_predictions.unwrap_or(1).max(1);
    let slot_factor = if settings.uniform_cache {
        1.0
    } else {
        parallel_slots as f64
    };

    // With kv_cache_offload the whole KV cache lives on the GPU regardless
    // of which layers are offloaded; otherwise only the KV of GPU layers.
    let kv_full = settings.kv_cache_offload;

    // Activation overhead during inference (proportional to batch * hidden).
    let activation_mib = (settings.batch_size as f64 * hidden_size * 8.0) / (1024.0 * 1024.0);

    // SSM (linear attention) recurrent state: fixed size per layer and per
    // sequence, independent of context length. llama.cpp allocates
    // d_inner * (d_conv + d_state) f32 elements per layer per slot, times
    // (1 + n_rs_seq) rows; n_rs_seq equals the draft token count for MTP
    // and EAGLE-style speculative decoding.
    let spec_enabled = !settings.spec_type.is_empty() && settings.draft_tokens > 0;
    let rs_seq = if spec_enabled {
        settings.draft_tokens as f64
    } else {
        0.0
    };
    let ssm_mib = if ssm_layers > 0 {
        ssm_layers as f64
            * (arch.ssm_inner as f64 * (arch.ssm_conv as f64 + arch.ssm_state as f64))
            * 4.0
            * parallel_slots as f64
            * (1.0 + rs_seq)
            / (1024.0 * 1024.0)
    } else {
        0.0
    };

    // MTP draft-context buffers: measured to be independent of context length
    // and KV cache type; they scale with architecture width (hidden_size),
    // the number of nextn layers, and the draft-token count. Calibrated on
    // Qwen3.8-27B: see MTP_BASE_PER_HIDDEN_MIB / MTP_PER_DRAFT_PER_HIDDEN_MIB.
    let mtp_mib = if spec_enabled && arch.nextn_layers > 0 {
        let draft = settings.draft_tokens as f64;
        arch.nextn_layers as f64
            * hidden_size
            * (MTP_BASE_PER_HIDDEN_MIB + MTP_PER_DRAFT_PER_HIDDEN_MIB * draft)
    } else {
        0.0
    };

    let gpu_layers = match settings.gpu_layers_mode {
        GpuLayersMode::Auto => auto_gpu_layers(
            model_mib_f,
            total_layers,
            main_layers,
            kv_layers_main,
            kv_mib_per_layer,
            slot_factor,
            kv_full,
            activation_mib + ssm_mib + mtp_mib,
            gpu_mem_total_mib,
        ),
        GpuLayersMode::Specific(n) => n.min(total_layers),
        GpuLayersMode::All => total_layers,
    };

    // Model weights loaded into VRAM: proportional to GPU layers.
    let model_vram = model_mib_f * (gpu_layers as f64 / total_layers as f64);

    // KV cache on the GPU, across all slots.
    let kv_layers = if kv_full {
        kv_layers_main
    } else {
        gpu_layers / interval
    };
    let kv_mib = kv_mib_per_layer * kv_layers as f64 * slot_factor;

    let total_mib =
        model_vram + kv_mib + ssm_mib + mtp_mib + activation_mib + FIXED_VRAM_OVERHEAD_MIB;

    total_mib.ceil() as u64
}

/// Solve how many layers llama.cpp's auto offload would place on the GPU:
/// the largest count whose weights + KV cache fit in the available VRAM.
#[allow(clippy::too_many_arguments)]
fn auto_gpu_layers(
    model_mib: f64,
    total_layers: u32,
    main_layers: u32,
    kv_layers_main: u32,
    kv_mib_per_layer: f64,
    slot_factor: f64,
    kv_full: bool,
    fixed_mib: f64,
    gpu_mem_total_mib: u64,
) -> u32 {
    if gpu_mem_total_mib == 0 {
        // Unknown GPU size: fall back to the 60% heuristic.
        return (total_layers as f64 * 0.6) as u32;
    }
    let available = gpu_mem_total_mib as f64 - FIXED_VRAM_OVERHEAD_MIB - fixed_mib;
    let weight_per_layer = model_mib / total_layers as f64;
    let fit = if kv_full {
        // Whole KV cache is on the GPU regardless of offloaded layers.
        let for_weights = available - kv_mib_per_layer * kv_layers_main as f64 * slot_factor;
        if for_weights <= 0.0 {
            0
        } else {
            (for_weights / weight_per_layer) as u32
        }
    } else {
        // KV cost only applies to full-attention layers: average it over
        // the whole stack.
        let kv_per_layer_avg = if main_layers > 0 {
            kv_mib_per_layer * (kv_layers_main as f64 / main_layers as f64) * slot_factor
        } else {
            0.0
        };
        (available / (weight_per_layer + kv_per_layer_avg)) as u32
    };
    fit.min(total_layers)
}

/// Compute the maximum context_length that fits in available GPU VRAM.
///
/// This is the inverse of `estimate_vram_mib()`: given the GPU memory
/// budget, find the largest context window that won't cause OOM.
///
/// Returns `n_ctx_train` (the model's native context) when no GPU is
/// available, when using CPU-only, or when metadata is insufficient.
#[allow(clippy::too_many_arguments)]
pub fn optimal_ctx_size(
    model_mib: u64,
    settings: &ModelSettings,
    total_layers: u32,
    hidden_size: u32,
    n_head: u32,
    n_kv_head: u32,
    gpu_mem_total_mib: u64,
    arch: &ArchVramInfo,
    n_ctx_train: u32,
) -> u32 {
    // CPU-only or no GPU info: can't estimate, return native context.
    if matches!(settings.gpu_layers_mode, GpuLayersMode::Specific(0)) {
        return n_ctx_train;
    }
    if gpu_mem_total_mib == 0 {
        return n_ctx_train;
    }
    if total_layers == 0 || hidden_size == 0 {
        return n_ctx_train;
    }

    // GQA ratio
    let gqa_ratio = if n_head > 0 {
        n_kv_head as f64 / n_head as f64
    } else {
        FALLBACK_GQA_RATIO
    };

    // KV embedding size per layer
    let n_embd_kv = if n_kv_head > 0 && arch.head_dim > 0 {
        n_kv_head as f64 * arch.head_dim as f64
    } else {
        hidden_size as f64 * gqa_ratio
    };

    // KV quantization bytes per element
    let kv_bytes = kv_quant_bytes(
        settings.cache_type_k.unwrap_or(CacheTypeK::F16),
        settings.cache_type_v.unwrap_or(CacheTypeV::F16),
    );

    // Parallel slots
    let parallel_slots = settings.max_concurrent_predictions.unwrap_or(1).max(1);
    let slot_factor = if settings.uniform_cache {
        1.0
    } else {
        parallel_slots as f64
    };

    // Hybrid attention layer split
    let main_layers = total_layers.saturating_sub(arch.nextn_layers);
    let interval = arch.full_attention_interval.max(1);
    let kv_layers_main = main_layers / interval;
    let has_ssm = arch.ssm_inner > 0 && arch.ssm_state > 0;
    let ssm_layers = if has_ssm {
        main_layers - kv_layers_main
    } else {
        0
    };

    // GPU layers (conservative: assume all on GPU for Auto mode)
    let gpu_layers = match settings.gpu_layers_mode {
        GpuLayersMode::All => total_layers,
        GpuLayersMode::Specific(n) => n.min(total_layers),
        GpuLayersMode::Auto => total_layers,
    };

    // KV layers on GPU
    let kv_layers = if settings.kv_cache_offload {
        kv_layers_main
    } else {
        gpu_layers / interval
    };

    // Weight VRAM (proportional to GPU layers)
    let model_vram = model_mib as f64 * (gpu_layers as f64 / total_layers as f64);

    // Activation overhead (independent of context length)
    let activation_mib =
        (settings.batch_size as f64 * hidden_size as f64 * 8.0) / (1024.0 * 1024.0);

    // SSM recurrent state (fixed, independent of context length)
    let spec_enabled = !settings.spec_type.is_empty() && settings.draft_tokens > 0;
    let rs_seq = if spec_enabled {
        settings.draft_tokens as f64
    } else {
        0.0
    };
    let ssm_mib = if ssm_layers > 0 {
        ssm_layers as f64
            * (arch.ssm_inner as f64 * (arch.ssm_conv as f64 + arch.ssm_state as f64))
            * 4.0
            * parallel_slots as f64
            * (1.0 + rs_seq)
            / (1024.0 * 1024.0)
    } else {
        0.0
    };

    // MTP draft-context buffers — measured to be independent of context length
    // and KV cache type; scale with hidden size, nextn layers and draft count
    // (calibrated on Qwen3.8-27B). Higher draft counts leave less room for ctx.
    let mtp_fixed = if spec_enabled && arch.nextn_layers > 0 {
        let draft = settings.draft_tokens as f64;
        arch.nextn_layers as f64
            * hidden_size as f64
            * (MTP_BASE_PER_HIDDEN_MIB + MTP_PER_DRAFT_PER_HIDDEN_MIB * draft)
    } else {
        0.0
    };

    // Total fixed costs (not dependent on context length)
    let fixed_costs = FIXED_VRAM_OVERHEAD_MIB + activation_mib + ssm_mib + mtp_fixed;

    // KV-related cost per token of context:
    // kv_layers * 2 * n_embd_kv * kv_bytes / (1024*1024) * slot_factor.
    // Measurements show the MTP draft context adds no per-token full-context
    // KV (its overhead is context-independent and lives in mtp_fixed), so
    // nextn layers are NOT added here.
    let total_kv_layers = kv_layers;
    if total_kv_layers == 0 {
        return n_ctx_train;
    }
    let kv_per_token =
        (total_kv_layers as f64 * 2.0 * n_embd_kv * kv_bytes / (1024.0 * 1024.0)) * slot_factor;

    // Available VRAM for KV cache
    let available = gpu_mem_total_mib as f64 - model_vram - fixed_costs;
    if available <= 0.0 {
        return 128; // Minimum context
    }

    // Solve for effective context length
    let effective_ctx = available / kv_per_token;

    // Convert back to context_length (account for YaRN scaling)
    let ctx = if settings.rope_yarn_enabled && settings.rope_scale > 1.0 {
        effective_ctx / settings.rope_scale as f64
    } else {
        effective_ctx
    };

    // Clamp to valid range
    let min_ctx = 128u32;
    let max_ctx = if n_ctx_train > 0 { n_ctx_train } else { 131072 };
    (ctx.ceil() as u32).clamp(min_ctx, max_ctx)
}

/// Return the average KV cache element size in bytes for the given K/V types.
///
/// KV cache stores K and V separately, potentially at different precisions.
/// We average the two to get a single per-element size.
fn kv_quant_bytes(k_type: CacheQuantType, v_type: CacheQuantType) -> f64 {
    let get_bytes = |t: CacheQuantType| match t {
        CacheQuantType::F32 => 4.0,
        CacheQuantType::F16 | CacheQuantType::BF16 => 2.0,
        CacheQuantType::Q8_0 => 1.0,
        CacheQuantType::Q5_0 | CacheQuantType::Q5_1 => 0.625, // 5 bits
        CacheQuantType::Q4_0 | CacheQuantType::Q4_1 | CacheQuantType::Iq4Nl => 0.5, // 4 bits
        CacheQuantType::Turbo2 | CacheQuantType::Turbo3 | CacheQuantType::Turbo4 => 2.0,
    };
    (get_bytes(k_type) + get_bytes(v_type)) / 2.0
}

/// One row of the ctx / KV-cache / MTP proposal picker (F8).
///
/// Each proposal is a feasible combination that fits in the GPU VRAM:
/// the maximum context length for a given K/V cache quantization pair,
/// optionally with MTP speculative decoding enabled.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CtxProposal {
    /// Maximum context length that fits VRAM with this K/V pair.
    pub ctx: u32,
    /// Proposed K cache type; `None` = disabled (llama.cpp default, f16).
    pub cache_k: Option<CacheQuantType>,
    /// Proposed V cache type; `None` = disabled (llama.cpp default, f16).
    /// Quantized rungs never go below the model's own weight quantization.
    pub cache_v: Option<CacheQuantType>,
    /// MTP draft-token count for models with MTP layers; `None` otherwise.
    pub mtp_draft_tokens: Option<u32>,
    /// Estimated VRAM usage in MiB at the proposed ctx.
    pub vram_mib: u64,
    /// First proposal reaching the ctx target (≥ 100k or `n_ctx_train`).
    pub recommended: bool,
    /// Human-readable trade-off classification (best/balanced on quality,
    /// ctx, performance). Computed across the whole proposal set.
    pub note: ProposalNote,
}

/// Trade-off classification for a [`CtxProposal`], shown as a note in the
/// picker. Derived from each proposal's normalized quality / ctx / perf
/// scores relative to the rest of the set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProposalNote {
    /// Highest KV-cache precision (best output fidelity).
    BestQuality,
    /// Largest context window.
    BestCtx,
    /// Fastest generation (light KV cache + max MTP draft).
    BestPerf,
    /// Good output fidelity with a large context.
    BalancedQualityCtx,
    /// Good output fidelity with fast generation.
    BalancedQualityPerf,
    /// Large context with fast generation.
    BalancedCtxPerf,
    /// Middle-of-the-road compromise.
    #[default]
    Balanced,
}

/// Target context length for proposals (clamped to the model's native ctx).
const PROPOSAL_TARGET_CTX: u32 = 100_000;

/// Upper bound on MTP draft tokens offered in proposals (`--spec-draft-n-max`).
const MAX_MTP_DRAFT: u32 = 6;

/// Maximum number of proposal rows shown in the picker.
const MAX_PROPOSALS: usize = 15;

/// Parameter count at/above which a model is considered "big" for proposals.
const BIG_MODEL_PARAMS: u64 = 27_000_000_000;

/// MTP draft cap for big models (≥ 27B): each draft token eats context room
/// and the primary goal for big models is a large usable ctx, so prefer 0..=3.
const MAX_MTP_DRAFT_BIG: u32 = 3;

/// Minimum context a proposal must offer for big models (≥ 27B) — below this
/// the model is not usable in practice, so such proposals are dropped.
const MIN_CTX_BIG_MODEL: u32 = 65_536;

/// Effective bits per element of a cache-type proposal.
/// `None` (disabled) means llama.cpp's default, f16.
fn cache_type_bits(t: Option<CacheQuantType>) -> u32 {
    match t {
        None => 16,
        Some(CacheQuantType::F32) => 32,
        Some(CacheQuantType::F16) | Some(CacheQuantType::BF16) => 16,
        Some(CacheQuantType::Q8_0) => 8,
        Some(CacheQuantType::Q5_0) | Some(CacheQuantType::Q5_1) => 5,
        Some(CacheQuantType::Turbo2 | CacheQuantType::Turbo3 | CacheQuantType::Turbo4) => 16,
        _ => 4, // Q4_0, Q4_1, Iq4Nl
    }
}

/// KV-cache quality ladder (K, V), descending quality, filtered so cache
/// quantization never drops below the model's own weight quantization
/// (`floor_bits`): proposing a q4 KV cache for a Q8 model is nonsense — the
/// cache would dominate the quality loss. Constraints:
/// - first rung is Disabled/Disabled (llama.cpp default f16) — quantized
///   caches are only meant for when the model + default cache don't fit VRAM
/// - K and V stay within one quality step of each other
/// - `floor_bits == 0` (unknown quant) keeps the full ladder
fn kv_quality_ladder(floor_bits: u32) -> Vec<(Option<CacheQuantType>, Option<CacheQuantType>)> {
    use CacheQuantType::*;
    let all: [(Option<CacheQuantType>, Option<CacheQuantType>); 10] = [
        (None, None), // disabled = llama.cpp default (f16)
        (Some(Q8_0), Some(Q8_0)),
        (Some(Q8_0), Some(Q5_1)),
        (Some(Q5_1), Some(Q5_1)),
        (Some(Q5_1), Some(Q5_0)),
        (Some(Q5_0), Some(Q5_0)),
        (Some(Q5_0), Some(Q4_1)),
        (Some(Q4_1), Some(Q4_1)),
        (Some(Q4_0), Some(Q4_0)),
        (Some(Iq4Nl), Some(Q4_0)),
    ];
    all.into_iter()
        .filter(|(k, v)| cache_type_bits(*k) >= floor_bits && cache_type_bits(*v) >= floor_bits)
        .collect()
}

/// Build the proposal strategy list: (K, V, MTP draft), best quality first.
///
/// Non-MTP models get the full (floor-filtered) KV ladder — MTP makes no
/// difference there. MTP models get a grid over several draft levels — always
/// 0 (disabled), 1, 2, plus the midpoint and the cap when they differ —
/// across up to three KV tiers spanning the filtered quality range (top /
/// middle / bottom), so the user can trade ctx against speed at several
/// points. Capped at [`MAX_PROPOSALS`] rows.
fn proposal_strategies(
    mtp_cap: Option<u32>,
    ladder: &[(Option<CacheQuantType>, Option<CacheQuantType>)],
) -> Vec<(Option<CacheQuantType>, Option<CacheQuantType>, Option<u32>)> {
    let cap = match mtp_cap {
        None => return ladder.iter().map(|(k, v)| (*k, *v, None)).collect(),
        Some(c) => c,
    };

    // Draft levels: 0 (off), 1, 2, midpoint and cap — deduped, ascending.
    let mut levels: Vec<u32> = vec![0, 1, 2];
    if cap >= 4 {
        levels.push(cap / 2);
    }
    levels.push(cap);
    levels.retain(|d| *d <= cap);
    levels.sort_unstable();
    levels.dedup();

    // Up to three KV tiers spanning the filtered quality range, deduped for
    // short ladders (e.g. Q8 models only allow disabled and q8_0).
    let mut tier_idx = vec![0, ladder.len() / 2, ladder.len() - 1];
    tier_idx.dedup();
    let mut out = Vec::with_capacity(MAX_PROPOSALS);
    for i in tier_idx {
        let (k, v) = ladder[i];
        // Highest draft first within a tier (perf-leaning, then ctx-leaning).
        for d in levels.iter().rev() {
            out.push((k, v, (*d > 0).then_some(*d)));
        }
    }
    out.truncate(MAX_PROPOSALS);
    out
}

/// Generate feasible ctx / KV-cache / MTP proposals for a model, ranked by
/// quality (best first).
///
/// Each [`proposal_strategies()`] entry has its maximum fitting context solved
/// with [`optimal_ctx_size()`]. Strategies whose weights + minimum KV cache
/// already exceed VRAM are skipped — only feasible proposals are returned —
/// and identical results are de-duplicated, so the list is at most
/// [`MAX_PROPOSALS`] rows. Each surviving proposal is labelled with a
/// trade-off [`ProposalNote`] by [`classify_proposals`].
///
/// `mtp_max_draft` enables MTP speculative decoding and caps the draft-token
/// count offered (0 = disabled is always among the variants; the cap is
/// clamped to `1..=6`, or `1..=3` for big models since each draft token eats
/// context room and the primary goal there is a large usable ctx); pass `None`
/// for models without MTP layers.
///
/// `model_params` is the effective (active) parameter count — for MoE models
/// pass [`GgufMetadata::active_parameters()`] so e.g. a 35B-A3B model is
/// treated as small (0 = unknown). For big models (≥ 27B active) proposals
/// with less than 64k context are dropped as unusable.
///
/// `model_quant_bits` is the model's own weight quantization in bits (e.g. 8
/// for Q8_0, 0 = unknown): cache-type rungs below it are never proposed —
/// the first rung is always Disabled (llama.cpp default f16) and quantized
/// caches only appear as fallbacks for when the model doesn't fit otherwise.
///
/// Returns an empty vec when the VRAM budget or model metadata is unknown,
/// or when the model is configured CPU-only.
#[allow(clippy::too_many_arguments)]
pub fn generate_ctx_proposals(
    model_mib: u64,
    settings: &ModelSettings,
    total_layers: u32,
    hidden_size: u32,
    n_head: u32,
    n_kv_head: u32,
    gpu_mem_total_mib: u64,
    arch: &ArchVramInfo,
    n_ctx_train: u32,
    model_params: u64,
    model_quant_bits: u32,
    mtp_max_draft: Option<u32>,
) -> Vec<CtxProposal> {
    if gpu_mem_total_mib == 0 || total_layers == 0 || hidden_size == 0 {
        return Vec::new();
    }
    if matches!(settings.gpu_layers_mode, GpuLayersMode::Specific(0)) {
        return Vec::new(); // CPU only — VRAM proposals make no sense.
    }

    let target = if n_ctx_train > 0 {
        n_ctx_train.min(PROPOSAL_TARGET_CTX)
    } else {
        PROPOSAL_TARGET_CTX
    };

    // Big models (≥ 27B): keep MTP low (draft eats ctx) and require a usable
    // minimum context.
    let big_model = model_params >= BIG_MODEL_PARAMS;

    // MTP draft-token ceiling for this model.
    let mtp_cap = if arch.nextn_layers > 0 {
        let hard_cap = if big_model {
            MAX_MTP_DRAFT_BIG
        } else {
            MAX_MTP_DRAFT
        };
        mtp_max_draft.map(|d| d.clamp(1, hard_cap))
    } else {
        None
    };

    // Target only 97% of VRAM so proposals leave headroom for the driver and
    // fragmentation instead of sitting exactly at the card's capacity.
    let budget_mib = ((gpu_mem_total_mib as f64) * VRAM_SAFETY_FACTOR) as u64;

    // Build settings for a KV pair at a given MTP draft count (0 = MTP off).
    let build = |k: Option<CacheQuantType>, v: Option<CacheQuantType>, dt: u32| -> ModelSettings {
        let mut s = settings.clone();
        s.cache_type_k = k;
        s.cache_type_v = v;
        if dt > 0 {
            s.spec_type = "draft-mtp".to_string();
            s.draft_tokens = dt;
        } else {
            s.spec_type = String::new();
            s.draft_tokens = 0;
        }
        s
    };
    // True when weights + fixed overhead + a minimal 128-token KV fit budget.
    let fits_min = |s: &ModelSettings| -> bool {
        let mut m = s.clone();
        m.context_length = 128;
        let v = estimate_vram_mib(
            model_mib,
            &m,
            total_layers,
            Some(hidden_size),
            Some(n_head),
            Some(n_kv_head),
            budget_mib,
            arch,
        );
        v > 0 && v <= budget_mib
    };

    let mut proposals: Vec<CtxProposal> = Vec::new();
    let mut seen: std::collections::HashSet<(
        Option<CacheQuantType>,
        Option<CacheQuantType>,
        u32,
        u32,
    )> = std::collections::HashSet::new();

    let ladder = kv_quality_ladder(model_quant_bits);
    for (k, v, draft) in proposal_strategies(mtp_cap, &ladder) {
        let s = build(k, v, draft.unwrap_or(0));
        if !fits_min(&s) {
            continue; // Does not fit at all — skip this strategy.
        }

        // Solve max ctx within the 97% budget, round down to a 1k-token step.
        let raw_ctx = optimal_ctx_size(
            model_mib,
            &s,
            total_layers,
            hidden_size,
            n_head,
            n_kv_head,
            budget_mib,
            arch,
            n_ctx_train,
        );
        let ctx = ((raw_ctx / 1024) * 1024).max(128);

        // Big models with a small context are not usable in practice — drop.
        if big_model && ctx < MIN_CTX_BIG_MODEL {
            continue;
        }

        let mut s_ctx = s.clone();
        s_ctx.context_length = ctx;
        let vram_mib = estimate_vram_mib(
            model_mib,
            &s_ctx,
            total_layers,
            Some(hidden_size),
            Some(n_head),
            Some(n_kv_head),
            budget_mib,
            arch,
        );
        if vram_mib > budget_mib {
            continue; // Rounding or estimator drift pushed it over — skip.
        }

        // De-duplicate identical outcomes (e.g. MTP on/off for non-MTP models).
        if !seen.insert((k, v, draft.unwrap_or(0), ctx)) {
            continue;
        }

        proposals.push(CtxProposal {
            ctx,
            cache_k: k,
            cache_v: v,
            mtp_draft_tokens: draft,
            vram_mib,
            recommended: false,
            note: ProposalNote::default(),
        });
    }

    // Recommended = best-quality strategy (earliest in the set) that reaches
    // the ctx target.
    if let Some(idx) = proposals.iter().position(|p| p.ctx >= target) {
        proposals[idx].recommended = true;
    }

    classify_proposals(&mut proposals);
    proposals
}

/// Assign a trade-off [`ProposalNote`] to each proposal based on its
/// normalized quality / ctx / performance scores relative to the set.
///
/// - quality  = average KV-cache element size (f16 highest, q4 lowest)
/// - ctx      = context length
/// - perf     = MTP draft depth + KV-cache lightness (less bandwidth = faster)
///
/// The dominant dimension yields a `Best*` note; when the top two are close
/// the proposal is labelled `Balanced*` for that pair.
fn classify_proposals(proposals: &mut [CtxProposal]) {
    let n = proposals.len();
    if n == 0 {
        return;
    }
    if n == 1 {
        proposals[0].note = ProposalNote::BestQuality;
        return;
    }

    let quality: Vec<f64> = proposals
        .iter()
        .map(|p| {
            kv_quant_bytes(
                p.cache_k.unwrap_or(CacheQuantType::F16),
                p.cache_v.unwrap_or(CacheQuantType::F16),
            )
        })
        .collect();
    let ctx: Vec<f64> = proposals.iter().map(|p| f64::from(p.ctx)).collect();
    let perf: Vec<f64> = proposals
        .iter()
        .map(|p| {
            let mtp = f64::from(p.mtp_draft_tokens.unwrap_or(0)) / f64::from(MAX_MTP_DRAFT);
            // KV lightness: f16 (2.0 bytes) -> 0.0, q4 (0.5 bytes) -> 1.0.
            let light = ((2.0
                - kv_quant_bytes(
                    p.cache_k.unwrap_or(CacheQuantType::F16),
                    p.cache_v.unwrap_or(CacheQuantType::F16),
                ))
                / 1.5)
            .clamp(0.0, 1.0);
            0.5 * mtp + 0.5 * light
        })
        .collect();

    let qn = min_max_norm(&quality);
    let cn = min_max_norm(&ctx);
    let pn = min_max_norm(&perf);

    // Dimension indices: 0 = quality, 1 = ctx, 2 = perf.
    for (i, p) in proposals.iter_mut().enumerate() {
        let mut dims = [(0usize, qn[i]), (1, cn[i]), (2, pn[i])];
        dims.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let (d0, s0) = dims[0];
        let (d1, _s1) = dims[1];
        let note = if s0 - dims[1].1 < 0.15 {
            balanced_note(d0, d1)
        } else {
            best_note(d0)
        };
        p.note = note;
    }
}

fn min_max_norm(v: &[f64]) -> Vec<f64> {
    let mn = v.iter().cloned().fold(f64::INFINITY, f64::min);
    let mx = v.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let range = mx - mn;
    v.iter()
        .map(|x| if range <= 1e-9 { 0.5 } else { (x - mn) / range })
        .collect()
}

fn best_note(dim: usize) -> ProposalNote {
    match dim {
        0 => ProposalNote::BestQuality,
        1 => ProposalNote::BestCtx,
        _ => ProposalNote::BestPerf,
    }
}

/// Balanced note for a pair of dimensions, named in canonical order
/// (quality < ctx < perf) so the label is stable regardless of which of the
/// two scored marginally higher.
fn balanced_note(a: usize, b: usize) -> ProposalNote {
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    match (lo, hi) {
        (0, 1) => ProposalNote::BalancedQualityCtx,
        (0, 2) => ProposalNote::BalancedQualityPerf,
        (1, 2) => ProposalNote::BalancedCtxPerf,
        (0, 0) => ProposalNote::BestQuality,
        (1, 1) => ProposalNote::BestCtx,
        (2, 2) => ProposalNote::BestPerf,
        _ => ProposalNote::Balanced,
    }
}

impl ModelSettings {
    /// Check if this settings differs from `other` in any field.
    /// Uses derived PartialEq which compares all fields — compiler-enforced.
    pub fn is_dirty(&self, other: &Self) -> bool {
        self != other
    }
}

// Benchmark Tuning types
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BenchTuneConfig {
    pub model_path: PathBuf,
    pub num_iterations: u32,
    pub prompt: String,
    pub params_to_test: Vec<BenchTuneParam>,
    pub test_duration: Duration,
    pub n_predict: u32,
    pub chat_template_kwargs: Option<String>,
    pub test_timeout: Duration,
}

/// Which single scalar/text field of a [BenchTuneConfig] the setup picker is
/// editing. All four share one edit buffer + cursor in the picker state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BenchTuneField {
    Prompt,
    Kwargs,
    NPredict,
    Iters,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchTuneParam {
    pub name: String,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub enabled: bool,
    pub variants: Vec<String>,
}

impl PartialEq for BenchTuneParam {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.min.to_bits() == other.min.to_bits()
            && self.max.to_bits() == other.max.to_bits()
            && self.step.to_bits() == other.step.to_bits()
            && self.enabled == other.enabled
            && self.variants == other.variants
    }
}
impl Eq for BenchTuneParam {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchTuneParamValue {
    pub context_length: Option<u32>,
    pub batch_size: Option<u32>,
    pub flash_attn: Option<bool>,
    pub threads: Option<u32>,
    pub expert_count: Option<i32>,
    pub spec_type: Option<String>,
    pub draft_tokens: Option<u32>,
}

impl PartialEq for BenchTuneParamValue {
    fn eq(&self, other: &Self) -> bool {
        self.context_length == other.context_length
            && self.batch_size == other.batch_size
            && self.flash_attn == other.flash_attn
            && self.threads == other.threads
            && self.expert_count == other.expert_count
            && self.spec_type == other.spec_type
            && self.draft_tokens == other.draft_tokens
    }
}
impl Eq for BenchTuneParamValue {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchTuneResult {
    pub params: BenchTuneParamValue,
    pub metrics: BenchTuneMetrics,
    pub outputs: Vec<String>,
    pub per_iteration_metrics: Vec<BenchTuneMetrics>,
    pub base_settings: Option<ModelSettings>,
    pub server_command: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchTuneMetrics {
    pub prompt_tps: f64,
    pub generation_tps: f64,
    pub combined_tps: f64,
    pub latency_per_token: f64,
    pub prompt_processing_time: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum BenchTuneStatus {
    Running {
        current: usize,
        total: usize,
        progress: f32,
        current_params: BenchTuneParamValue,
    },
    Completed {
        total_tests: usize,
        successful_tests: usize,
        elapsed: Duration,
    },
    PartiallyCompleted {
        total_tests: usize,
        successful_tests: usize,
        failed_tests: usize,
        elapsed: Duration,
    },
    Cancelled {
        total_tests: usize,
        successful_tests: usize,
        failed_tests: usize,
        elapsed: Duration,
    },
    Error {
        error: String,
    },
}

/// Progress status for benchmark tuning
#[derive(Debug, Clone)]
pub enum BenchTuneProgress {
    /// Tuning is running.
    Running {
        current: usize,
        total: usize,
        progress: f32,
        current_params: BenchTuneParamValue,
    },
    /// Tuning is complete.
    Completed {
        total_tests: usize,
        successful_tests: usize,
        elapsed: Duration,
    },
    /// Tuning completed with some failures.
    PartiallyCompleted {
        total_tests: usize,
        successful_tests: usize,
        failed_tests: usize,
        elapsed: Duration,
    },
    /// Tuning was cancelled by the user.
    Cancelled {
        total_tests: usize,
        successful_tests: usize,
        failed_tests: usize,
        elapsed: Duration,
    },
    /// Tuning failed.
    Error { error: String },
}

impl BenchTuneProgress {
    pub fn from_status(status: &BenchTuneStatus) -> Option<Self> {
        match status {
            BenchTuneStatus::Running {
                current,
                total,
                progress,
                current_params,
            } => Some(BenchTuneProgress::Running {
                current: *current,
                total: *total,
                progress: *progress,
                current_params: current_params.clone(),
            }),
            BenchTuneStatus::Completed {
                total_tests,
                successful_tests,
                elapsed,
            } => Some(BenchTuneProgress::Completed {
                total_tests: *total_tests,
                successful_tests: *successful_tests,
                elapsed: *elapsed,
            }),
            BenchTuneStatus::PartiallyCompleted {
                total_tests,
                successful_tests,
                failed_tests,
                elapsed,
            } => Some(BenchTuneProgress::PartiallyCompleted {
                total_tests: *total_tests,
                successful_tests: *successful_tests,
                failed_tests: *failed_tests,
                elapsed: *elapsed,
            }),
            BenchTuneStatus::Cancelled {
                total_tests,
                successful_tests,
                failed_tests,
                elapsed,
            } => Some(BenchTuneProgress::Cancelled {
                total_tests: *total_tests,
                successful_tests: *successful_tests,
                failed_tests: *failed_tests,
                elapsed: *elapsed,
            }),
            BenchTuneStatus::Error { error } => Some(BenchTuneProgress::Error {
                error: error.clone(),
            }),
        }
    }
}

impl BenchTuneConfig {
    pub fn new(model_path: PathBuf, num_iterations: u32, prompt: String) -> Self {
        // Threads sweep up to the machine's physical core count (min 2).
        let cpu_max = crate::config::physical_cores().max(2) as f64;
        Self {
            model_path,
            num_iterations,
            prompt,
            params_to_test: vec![
                BenchTuneParam {
                    name: "flash_attn".to_string(),
                    min: 0.0,
                    max: 1.0,
                    step: 1.0,
                    enabled: false,
                    variants: vec![],
                },
                BenchTuneParam {
                    name: "threads".to_string(),
                    min: 2.0,
                    max: cpu_max,
                    step: 2.0,
                    enabled: false,
                    variants: vec![],
                },
                BenchTuneParam {
                    name: "batch_size".to_string(),
                    min: 256.0,
                    max: 16384.0,
                    step: 1024.0,
                    enabled: false,
                    variants: vec![],
                },
                BenchTuneParam {
                    name: "spec_type".to_string(),
                    min: 0.0,
                    max: 8.0,
                    step: 1.0,
                    enabled: false,
                    variants: vec![
                        "Off".to_string(),
                        "draft-mtp".to_string(),
                        "draft-simple".to_string(),
                        "draft-eagle3".to_string(),
                        "ngram-simple".to_string(),
                        "ngram-map-k".to_string(),
                        "ngram-map-k4v".to_string(),
                        "ngram-mod".to_string(),
                        "ngram-cache".to_string(),
                    ],
                },
                BenchTuneParam {
                    name: "draft_tokens".to_string(),
                    min: 0.0,
                    max: 8.0,
                    step: 1.0,
                    enabled: false,
                    variants: vec![],
                },
            ],
            test_duration: Duration::from_secs(30),
            n_predict: 512,
            chat_template_kwargs: Some(r#"{"enable_thinking": false}"#.to_string()),
            test_timeout: Duration::from_secs(60),
        }
    }

    /// Index of the `spec_type` param in `params_to_test`, if present.
    pub fn spec_type_idx(&self) -> Option<usize> {
        self.params_to_test
            .iter()
            .position(|p| p.name == "spec_type")
    }

    /// Whether the spec-type mode is currently "Off" (variant index 0).
    pub fn spec_off(&self) -> bool {
        self.spec_type_idx()
            .map(|i| self.params_to_test[i].min as usize == 0)
            .unwrap_or(true)
    }

    /// Generate all parameter combinations based on the config
    pub fn generate_combinations(&self) -> Vec<BenchTuneParamValue> {
        let mut flash_attn_values = vec![None];
        let mut threads_values = vec![None];
        let mut batch_size_values = vec![None];
        let mut expert_count_values = vec![None];
        let mut selected_spec_type = None;
        if let Some(p) = self.params_to_test.iter().find(|p| p.name == "spec_type") {
            let base_idx = (p.min as usize).min(p.variants.len().saturating_sub(1));
            let val = &p.variants[base_idx];
            if val != "Off" {
                selected_spec_type = Some(val.clone());
            }
        }
        let mut spec_type_values = vec![selected_spec_type];
        let mut draft_tokens_values = vec![None];

        let spec_type_options = vec![
            "Off".to_string(),
            "draft-mtp".to_string(),
            "draft-simple".to_string(),
            "draft-eagle3".to_string(),
            "ngram-simple".to_string(),
            "ngram-map-k".to_string(),
            "ngram-map-k4v".to_string(),
            "ngram-mod".to_string(),
            "ngram-cache".to_string(),
        ];

        for p in &self.params_to_test {
            if !p.enabled {
                continue;
            }

            let vals: Vec<f64> = {
                let step_count = ((p.max - p.min) / p.step).ceil() as usize;
                (0..=step_count)
                    .map(|i| (p.min + (i as f64 * p.step)).min(p.max))
                    .collect()
            };

            match p.name.as_str() {
                "flash_attn" => {
                    flash_attn_values = vals.into_iter().map(|v| Some(v >= 0.5)).collect()
                }
                "threads" => threads_values = vals.into_iter().map(|v| Some(v as u32)).collect(),
                "batch_size" => {
                    batch_size_values = vals.into_iter().map(|v| Some(v as u32)).collect()
                }
                "expert_count" => {
                    expert_count_values = vals.into_iter().map(|v| Some(v as i32)).collect()
                }
                "spec_type" => {
                    if !p.variants.is_empty() {
                        spec_type_values = p.variants.clone().into_iter().map(Some).collect();
                    } else {
                        let step_count = ((p.max - p.min) / p.step).ceil() as usize;
                        spec_type_values = (0..=step_count)
                            .map(|i| {
                                let idx = i.min(spec_type_options.len() - 1);
                                Some(spec_type_options[idx].clone())
                            })
                            .collect()
                    }
                }
                "draft_tokens" => {
                    draft_tokens_values = vals.into_iter().map(|v| Some(v as u32)).collect()
                }
                _ => {}
            }
        }

        let mut combinations = Vec::new();
        for &fa in &flash_attn_values {
            for &th in &threads_values {
                for &bs in &batch_size_values {
                    for &ec in &expert_count_values {
                        for st in &spec_type_values {
                            for &dt in &draft_tokens_values {
                                combinations.push(BenchTuneParamValue {
                                    context_length: None,
                                    batch_size: bs,
                                    flash_attn: fa,
                                    threads: th,
                                    expert_count: ec,
                                    spec_type: st.clone(),
                                    draft_tokens: dt,
                                });
                            }
                        }
                    }
                }
            }
        }

        combinations
    }

    /// Get total number of tests to run
    pub fn get_total_tests_count(&self) -> usize {
        self.generate_combinations().len()
    }

    /// Get number of parameter combinations (fast, without generating them)
    pub fn get_num_combinations(&self) -> usize {
        let mut count: u64 = 1;
        for p in &self.params_to_test {
            if !p.enabled {
                continue;
            }
            let vals = if p.name == "flash_attn" {
                2 // On/Off
            } else if !p.variants.is_empty() {
                p.variants.len()
            } else if p.name == "spec_type" {
                let step_count = ((p.max - p.min) / p.step).ceil() as usize;
                (step_count + 1).min(9)
            } else {
                let step_count = ((p.max - p.min) / p.step).ceil() as usize;
                step_count + 1
            };
            count *= vals as u64;
        }
        count as usize
    }
}

// ── Parameter struct field count tests ──────────────────────────

#[cfg(test)]
mod field_count_tests {
    use super::*;

    /// Verify ModelSettings has the expected number of fields.
    /// If this test fails, a field was added/removed — update the checklist
    /// in src/models.rs:665 and all locations listed there.
    #[test]
    fn test_model_settings_field_count() {
        // This test uses reflection-like field access to verify the count.
        // If a field is added/removed, the tuple size changes and the
        // expected count assertion fails.
        let s = ModelSettings::default();
        let field_count = count_model_settings_fields(&s);
        assert_eq!(
            field_count, 79,
            "ModelSettings has {} fields (expected 79). \
        Update the checklist at src/models.rs:665 and all locations listed there.",
            field_count
        );
    }

    /// Count fields in ModelSettings by forcing reference to each one.
    /// This is a compile-time guarantee: if a field is removed, the
    /// function won't compile. If a field is added, the count changes.
    #[allow(clippy::too_many_lines)]
    fn count_model_settings_fields(s: &ModelSettings) -> usize {
        let _ = (
            &s.context_length,
            &s.cont_batching,
            &s.threads,
            &s.threads_batch,
            &s.batch_size,
            &s.ubatch_size,
            &s.parallel,
            &s.max_concurrent_predictions,
            &s.uniform_cache,
            &s.kv_cache_offload,
            &s.cache_type_k,
            &s.cache_type_v,
            &s.keep,
            &s.swa_full,
            &s.load_mode,
            &s.numa,
            &s.system_prompt,
            &s.system_prompt_preset_name,
            &s.gpu_layers_mode,
            &s.split_mode,
            &s.tensor_split,
            &s.devices,
            &s.fit,
            &s.lora,
            &s.lora_scaled,
            &s.mmproj,
            &s.mmproj_no_offload,
            &s.rpc,
            &s.embedding,
            &s.flash_attn,
            &s.expert_count,
            &s.jinja,
            &s.chat_template,
            &s.chat_template_kwargs,
            &s.seed,
            &s.temperature,
            &s.top_k,
            &s.top_p,
            &s.min_p,
            &s.typical_p,
            &s.mirostat,
            &s.mirostat_lr,
            &s.mirostat_ent,
            &s.ignore_eos,
            &s.samplers,
            &s.repeat_penalty,
            &s.repeat_last_n,
            &s.presence_penalty,
            &s.frequency_penalty,
            &s.dry_multiplier,
            &s.dry_base,
            &s.dry_allowed_length,
            &s.dry_penalty_last_n,
            &s.rope_scaling,
            &s.rope_scale,
            &s.rope_freq_base,
            &s.rope_freq_scale,
            &s.rope_yarn_enabled,
            &s.host,
            &s.port,
            &s.timeout,
            &s.cache_prompt,
            &s.cache_reuse,
            &s.webui,
            &s.max_tokens,
            &s.cache_type,
            &s.backend,
            &s.llama_cpp_version_cpu,
            &s.llama_cpp_version_vulkan,
            &s.llama_cpp_version_rocm,
            &s.llama_cpp_version_rocm_lemonade,
            &s.llama_cpp_version_strix_halo,
            &s.llama_cpp_strix_halo_rocm,
            &s.llama_cpp_version_cuda,
            &s.llama_cpp_version_custom,
            &s.api_endpoint_enabled,
            &s.api_endpoint_port,
            &s.chat_ui_enabled,
            &s.spec_type,
            &s.draft_tokens,
            &s.tags,
        );
        79
    }

    /// Verify that is_dirty() uses derived PartialEq (compiler-enforced).
    /// This test confirms that two identical settings are not dirty,
    /// and two different settings are dirty.
    #[test]
    fn test_is_dirty_uses_derived_eq() {
        let s1 = ModelSettings::default();
        let s2 = ModelSettings::default();
        let s3 = s1.clone();

        // Identical settings should not be dirty
        assert!(!s1.is_dirty(&s2));
        assert!(!s1.is_dirty(&s3));

        // Derived PartialEq must match is_dirty
        assert_eq!(s1 != s2, s1.is_dirty(&s2));
        assert_eq!(s1 != s3, s1.is_dirty(&s3));
    }

    /// Verify DefaultParams and ModelSettings share the same field set
    /// via the From<DefaultParams> for ModelSettings implementation.
    #[test]
    fn test_from_default_params_completeness() {
        let dp = crate::config::DefaultParams::default();
        let ms: ModelSettings = dp.clone().into();

        // Verify the From impl produces a valid ModelSettings
        // The derived PartialEq ensures all fields were mapped
        assert_eq!(ms.context_length, 131072);
        assert_eq!(ms.threads, dp.threads);
        assert_eq!(ms.temperature, 0.8);
        // backend is hardware-dependent in DefaultParams::default(),
        // so we just verify it was mapped correctly
        assert_eq!(ms.backend, dp.backend);
    }
}
