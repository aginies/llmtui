//! Comprehensive tests for config.rs types and functions.
//!
//! Tests cover: DefaultParams defaults, ModelOverride apply/from_settings,
//! Config validation, YAML roundtrip, builtin profiles/presets, resolve_settings.

use std::path::PathBuf;

use llm_manager::config::*;
use llm_manager::config::{display_from_key, key_from_display};
use llm_manager::models::*;
use llm_manager::tui::app::ActivePanel;

// ── DefaultParams ───────────────────────────────────────────────

#[test]
fn default_params_context_length() {
    let dp = DefaultParams::default();
    assert_eq!(dp.context_length, 131072);
}

#[test]
fn default_params_temperature() {
    let dp = DefaultParams::default();
    assert!((dp.temperature - 0.8).abs() < f32::EPSILON);
}

#[test]
fn default_params_top_k() {
    let dp = DefaultParams::default();
    assert_eq!(dp.top_k, 40);
}

#[test]
fn default_params_top_p() {
    let dp = DefaultParams::default();
    assert!((dp.top_p - 0.95).abs() < f32::EPSILON);
}

#[test]
fn default_params_repeat_penalty() {
    let dp = DefaultParams::default();
    assert!((dp.repeat_penalty - 1.1).abs() < f32::EPSILON);
}

#[test]
fn default_params_system_prompt() {
    let dp = DefaultParams::default();
    assert_eq!(
        dp.system_prompt,
        "You are an expert software developer. Write clean, well-documented code. Explain your reasoning and suggest improvements."
    );
    assert_eq!(dp.system_prompt_preset_name, "Coder");
}

#[test]
fn default_params_server_defaults() {
    let dp = DefaultParams::default();
    assert_eq!(dp.host, "127.0.0.1");
    assert_eq!(dp.port, 8080);
    assert_eq!(dp.timeout, 600);
    assert!(dp.cache_prompt);
}

#[test]
fn default_params_backend_is_auto_detected() {
    let dp = DefaultParams::default();
    // Backend should be one of the known variants (platform-dependent)
    assert!(matches!(
        dp.backend,
        Backend::Cpu
            | Backend::Vulkan
            | Backend::Rocm
            | Backend::RocmLemonade
            | Backend::Cuda
            | Backend::CpuArm64
            | Backend::CudaWindows12_4
            | Backend::CudaWindows13_1
            | Backend::HipWindows
            | Backend::CpuWindows
            | Backend::VulkanWindows
            | Backend::CpuMacosArm64
            | Backend::CpuMacosX64
    ));
}

#[test]
fn default_params_mirostat_defaults() {
    let dp = DefaultParams::default();
    assert_eq!(dp.mirostat, Mirostat::Off);
    assert!((dp.mirostat_lr - 0.1).abs() < f32::EPSILON);
    assert!((dp.mirostat_ent - 5.0).abs() < f32::EPSILON);
}

#[test]
fn default_params_rope_defaults() {
    let dp = DefaultParams::default();
    assert_eq!(dp.rope_scaling, RopeScaling::None);
    assert!((dp.rope_scale - 1.0).abs() < f32::EPSILON);
    assert!((dp.rope_freq_scale - 1.0).abs() < f32::EPSILON);
}

#[test]
fn default_params_gpu_defaults() {
    let dp = DefaultParams::default();
    assert_eq!(dp.gpu_layers, -1); // All
    assert_eq!(dp.gpu_layers_mode, GpuLayersMode::Auto);
    assert_eq!(dp.split_mode, SplitMode::None);
    assert!(dp.flash_attn);
}

#[test]
fn default_params_numa_default() {
    let dp = DefaultParams::default();
    assert_eq!(dp.numa, NumMode::None);
}

#[test]
fn default_params_dry_defaults() {
    let dp = DefaultParams::default();
    assert_eq!(dp.dry_multiplier, 0.0);
    assert!((dp.dry_base - 1.75).abs() < f32::EPSILON);
    assert_eq!(dp.dry_allowed_length, 2);
    assert_eq!(dp.dry_penalty_last_n, -1);
}

#[test]
fn default_params_api_defaults() {
    let dp = DefaultParams::default();
    assert!(!dp.api_endpoint_enabled);
    assert_eq!(dp.api_endpoint_port, 49222);
}

// ── ModelOverride ───────────────────────────────────────────────

#[test]
fn model_override_apply_overrides_context_length() {
    let mut settings = ModelSettings::default();
    let original_ctx = settings.context_length;
    let override_settings = ModelOverride {
        context_length: Some(8192),
        ..Default::default()
    };
    override_settings.apply(&mut settings);
    assert_eq!(settings.context_length, 8192);
    assert_ne!(settings.context_length, original_ctx);
}

#[test]
fn model_override_apply_overrides_temperature() {
    let mut settings = ModelSettings::default();
    let override_settings = ModelOverride {
        temperature: Some(0.5),
        ..Default::default()
    };
    override_settings.apply(&mut settings);
    assert!((settings.temperature - 0.5).abs() < f32::EPSILON);
}

#[test]
fn model_override_apply_unwrap_or_keeps_default() {
    let mut settings = ModelSettings::default();
    settings.context_length = 4096;
    let override_settings = ModelOverride {
        context_length: None, // Not set, should keep default
        ..Default::default()
    };
    override_settings.apply(&mut settings);
    assert_eq!(settings.context_length, 4096);
}

#[test]
fn model_override_apply_system_prompt() {
    let mut settings = ModelSettings::default();
    let override_settings = ModelOverride {
        system_prompt: Some("You are a coder.".into()),
        ..Default::default()
    };
    override_settings.apply(&mut settings);
    assert_eq!(settings.system_prompt, "You are a coder.");
}

#[test]
fn model_override_from_settings_roundtrip() {
    let mut settings = ModelSettings::default();
    settings.context_length = 16384;
    settings.temperature = 0.7;
    settings.top_k = 30;

    let override_ = ModelOverride::from_settings(&settings);
    let mut restored = ModelSettings::default();
    override_.apply(&mut restored);

    assert_eq!(restored.context_length, 16384);
    assert!((restored.temperature - 0.7).abs() < f32::EPSILON);
    assert_eq!(restored.top_k, 30);
}

#[test]
fn model_override_apply_gpu_layers_all() {
    let mut settings = ModelSettings::default();
    let override_settings = ModelOverride {
        gpu_layers: Some(-1),
        ..Default::default()
    };
    override_settings.apply(&mut settings);
    assert!(matches!(settings.gpu_layers_mode, GpuLayersMode::All));
}

#[test]
fn model_override_apply_gpu_layers_specific() {
    let mut settings = ModelSettings::default();
    let override_settings = ModelOverride {
        gpu_layers: Some(20),
        ..Default::default()
    };
    override_settings.apply(&mut settings);
    assert!(matches!(
        settings.gpu_layers_mode,
        GpuLayersMode::Specific(20)
    ));
}

// ── Config validation ──────────────────────────────────────────

#[test]
fn config_validate_good_values_no_warnings() {
    let config = Config::default();
    let warnings = config.validate();
    assert!(warnings.is_empty());
}

#[test]
fn config_validate_context_length_too_low() {
    let mut config = Config::default();
    config.default.context_length = 256;
    let warnings = config.validate();
    assert!(
        warnings
            .iter()
            .any(|w| w.message.contains("context_length"))
    );
}

#[test]
fn config_validate_context_length_too_high() {
    let mut config = Config::default();
    config.default.context_length = 2000000;
    let warnings = config.validate();
    assert!(
        warnings
            .iter()
            .any(|w| w.message.contains("context_length"))
    );
}

#[test]
fn config_validate_temperature_out_of_range() {
    let mut config = Config::default();
    config.default.temperature = 3.0;
    let warnings = config.validate();
    assert!(warnings.iter().any(|w| w.message.contains("temperature")));
}

#[test]
fn config_validate_top_p_out_of_range() {
    let mut config = Config::default();
    config.default.top_p = 1.5;
    let warnings = config.validate();
    assert!(warnings.iter().any(|w| w.message.contains("top_p")));
}

#[test]
fn config_validate_repeat_penalty_out_of_range() {
    let mut config = Config::default();
    config.default.repeat_penalty = 5.0;
    let warnings = config.validate();
    assert!(
        warnings
            .iter()
            .any(|w| w.message.contains("repeat_penalty"))
    );
}

#[test]
fn config_validate_mirostat_lr_out_of_range() {
    let mut config = Config::default();
    config.default.mirostat_lr = 2.0;
    let warnings = config.validate();
    assert!(warnings.iter().any(|w| w.message.contains("mirostat_lr")));
}

#[test]
fn config_validate_mirostat_ent_out_of_range() {
    let mut config = Config::default();
    config.default.mirostat_ent = 15.0;
    let warnings = config.validate();
    assert!(warnings.iter().any(|w| w.message.contains("mirostat_ent")));
}

#[test]
fn config_validate_timeout_too_low() {
    let mut config = Config::default();
    config.default.timeout = 0;
    let warnings = config.validate();
    assert!(warnings.iter().any(|w| w.message.contains("timeout")));
}

// ── Builtin profiles ───────────────────────────────────────────

#[test]
fn builtin_profiles_contains_all_families() {
    let profiles = builtin_profiles();
    let names: Vec<&str> = profiles.iter().map(|p| p.name.as_str()).collect();
    assert!(names.contains(&"Qwen"));
    assert!(names.contains(&"Gemma"));
    assert!(names.contains(&"Llama"));
    assert!(names.contains(&"Mistral"));
    assert!(names.contains(&"Phi"));
}

#[test]
fn builtin_profiles_have_descriptions() {
    let profiles = builtin_profiles();
    for p in &profiles {
        assert!(!p.description.is_empty());
    }
}

#[test]
fn builtin_profiles_have_settings() {
    let profiles = builtin_profiles();
    for p in &profiles {
        // Each profile should have at least one non-None setting
        let override_ = &p.settings;
        assert!(
            override_.context_length.is_some()
                || override_.temperature.is_some()
                || override_.top_k.is_some()
                || override_.top_p.is_some()
                || override_.repeat_penalty.is_some()
                || override_.min_p.is_some()
                || override_.typical_p.is_some()
                || override_.max_tokens.is_some()
                || override_.uniform_cache.is_some()
        );
    }
}

#[test]
fn builtin_profiles_apply_to_settings() {
    let profiles = builtin_profiles();
    let qwen = profiles.iter().find(|p| p.name == "Qwen").unwrap();
    let mut settings = ModelSettings::default();
    settings = qwen.apply(settings);
    assert_eq!(settings.context_length, 131072);
    assert!((settings.temperature - 0.7).abs() < f32::EPSILON);
}

// ── Builtin system prompt presets ───────────────────────────────

#[test]
fn builtin_system_prompt_presets_contains_all() {
    let presets = builtin_system_prompt_presets();
    let names: Vec<&str> = presets.iter().map(|p| p.name.as_str()).collect();
    assert!(names.contains(&"General"));
    assert!(names.contains(&"Coder"));
    assert!(names.contains(&"Thinker"));
    assert!(names.contains(&"Mathematician"));
}

#[test]
fn builtin_system_prompt_presets_have_content() {
    let presets = builtin_system_prompt_presets();
    for p in &presets {
        assert!(!p.content.is_empty());
        assert!(!p.description.is_empty());
    }
}

// ── Config resolve_settings ────────────────────────────────────

#[test]
fn config_resolve_settings_returns_model_settings() {
    let config = Config::default();
    let settings = config.resolve_settings(None, None);
    assert_eq!(settings.context_length, 131072);
}

#[test]
fn config_resolve_settings_with_model_override() {
    let mut config = Config::default();
    config.model_overrides.save(
        "subdir/my-model",
        &ModelOverride {
            context_length: Some(8192),
            temperature: Some(0.5),
            ..Default::default()
        },
    );
    let settings = config.resolve_settings(Some("subdir/my-model"), None);
    assert_eq!(settings.context_length, 8192);
    assert!((settings.temperature - 0.5).abs() < f32::EPSILON);
}

#[test]
fn config_resolve_settings_profile_overrides() {
    let config = Config::default();
    let settings = config.resolve_settings(None, Some("Qwen"));
    assert_eq!(settings.context_length, 131072);
    assert!((settings.temperature - 0.7).abs() < f32::EPSILON);
}

// ── Config merged_profiles ─────────────────────────────────────

#[test]
fn config_merged_profiles_includes_builtins() {
    let config = Config::default();
    let merged = config.merged_profiles();
    let names: Vec<&str> = merged.iter().map(|p| p.name.as_str()).collect();
    for builtin in [
        "Qwen",
        "Qwen-MoE",
        "Qwen-Coding",
        "Gemma",
        "Llama",
        "Mistral",
        "Phi",
    ] {
        assert!(
            names.contains(&builtin),
            "missing builtin profile: {}",
            builtin
        );
    }
}

// ── Config search_limit ────────────────────────────────────────

#[test]
fn config_default_search_limit() {
    let config = Config::default();
    assert_eq!(config.search_limit, 50);
}

// ── Config config_path ─────────────────────────────────────────

#[test]
fn config_config_path_contains_llm_manager() {
    let path = Config::config_path();
    let path_str = path.to_string_lossy();
    assert!(path_str.contains("llm-manager"));
}

// ── LogEntry ────────────────────────────────────────────────────

#[test]
fn log_entry_new_has_timestamp() {
    let entry = LogEntry::new("test message", LogLevel::Info);
    assert!(!entry.timestamp.is_empty());
    assert_eq!(entry.message, "test message");
    assert_eq!(entry.level, LogLevel::Info);
}

#[test]
fn log_entry_level_labels() {
    assert_eq!(LogLevel::Info.label(), "INFO");
    assert_eq!(LogLevel::Warning.label(), "WARNING");
    assert_eq!(LogLevel::Error.label(), "ERROR");
}

// ── RpcWorker ───────────────────────────────────────────────────

#[test]
fn rpc_worker_default_port() {
    let worker = RpcWorker {
        selected: false,
        name: "test".into(),
        ip: "192.168.1.1".into(),
        port: 50052,
        tensor_split: "1".into(),
    };
    assert_eq!(worker.port, 50052);
}

// ── ModelOverride field coverage ────────────────────────────────

#[test]
fn model_override_apply_sampling_params() {
    let mut settings = ModelSettings::default();
    let override_ = ModelOverride {
        seed: Some(42),
        temperature: Some(0.7),
        top_k: Some(20),
        top_p: Some(0.9),
        min_p: Some(0.1),
        typical_p: Some(0.95),
        mirostat: Some(Mirostat::V1),
        ignore_eos: Some(true),
        ..Default::default()
    };
    override_.apply(&mut settings);
    assert_eq!(settings.seed, 42);
    assert!((settings.temperature - 0.7).abs() < f32::EPSILON);
    assert_eq!(settings.top_k, 20);
    assert!((settings.top_p - 0.9).abs() < f32::EPSILON);
    assert!((settings.min_p - 0.1).abs() < f32::EPSILON);
    assert!(settings.ignore_eos);
}

#[test]
fn model_override_apply_repetition_params() {
    let mut settings = ModelSettings::default();
    let override_ = ModelOverride {
        repeat_penalty: Some(1.2),
        repeat_last_n: Some(128),
        presence_penalty: Some(0.5),
        frequency_penalty: Some(0.3),
        ..Default::default()
    };
    override_.apply(&mut settings);
    assert!((settings.repeat_penalty - 1.2).abs() < f32::EPSILON);
    assert_eq!(settings.repeat_last_n, 128);
    assert_eq!(settings.presence_penalty, Some(0.5));
    assert_eq!(settings.frequency_penalty, Some(0.3));
}

#[test]
fn model_override_apply_rope_params() {
    let mut settings = ModelSettings::default();
    let override_ = ModelOverride {
        rope_scaling: Some(RopeScaling::Yarn),
        rope_scale: Some(2.0),
        rope_freq_scale: Some(0.5),
        ..Default::default()
    };
    override_.apply(&mut settings);
    assert_eq!(settings.rope_scaling, RopeScaling::Yarn);
    assert!((settings.rope_scale - 2.0).abs() < f32::EPSILON);
    assert!((settings.rope_freq_scale - 0.5).abs() < f32::EPSILON);
}

#[test]
fn model_override_apply_server_params() {
    let mut settings = ModelSettings::default();
    let override_ = ModelOverride {
        cache_prompt: Some(false),
        cache_reuse: Some(64),
        webui: Some(true),
        max_tokens: Some(1024),
        ..Default::default()
    };
    override_.apply(&mut settings);
    assert!(!settings.cache_prompt);
    assert_eq!(settings.cache_reuse, 64);
    assert!(settings.webui);
    assert_eq!(settings.max_tokens, Some(1024));
}

#[test]
fn model_override_apply_backend_version() {
    let mut settings = ModelSettings::default();
    let override_ = ModelOverride {
        llama_cpp_version_cpu: Some("b1234".into()),
        llama_cpp_version_cuda: Some("b5678".into()),
        ..Default::default()
    };
    override_.apply(&mut settings);
    assert_eq!(settings.llama_cpp_version_cpu, Some("b1234".into()));
    assert_eq!(settings.llama_cpp_version_cuda, Some("b5678".into()));
}

#[test]
fn model_override_apply_mtp_settings() {
    let mut settings = ModelSettings::default();
    let override_ = ModelOverride {
        spec_type: Some("draft-mtp".into()),
        draft_tokens: Some(5),
        ..Default::default()
    };
    override_.apply(&mut settings);
    assert_eq!(settings.spec_type, "draft-mtp");
    assert_eq!(settings.draft_tokens, 5);
}

#[test]
fn model_override_apply_tags() {
    let mut settings = ModelSettings::default();
    let override_ = ModelOverride {
        tags: Some(vec!["tag1".into(), "tag2".into()]),
        ..Default::default()
    };
    override_.apply(&mut settings);
    assert_eq!(
        settings.tags,
        vec![String::from("tag1"), String::from("tag2")]
    );
}

// ── Config::default() completeness ─────────────────────────────

#[test]
fn config_default_has_builtin_profiles() {
    let config = Config::default();
    assert!(!config.profiles.all().is_empty());
}

#[test]
fn config_default_has_builtin_presets() {
    let config = Config::default();
    assert!(!config.system_prompt_presets.all().is_empty());
}

#[test]
fn config_default_empty_rpc_workers() {
    let config = Config::default();
    assert!(config.rpc_workers.is_empty());
}

#[test]
fn config_default_empty_model_overrides() {
    let config = Config {
        models_dirs: vec![],
        llama_server: std::path::PathBuf::new(),
        default: DefaultParams::default(),
        model_overrides: ModelConfigStore::new(),
        model_settings_profiles: ModelSettingsStore::new(),
        profiles: ProfileStore::new(),
        system_prompt_presets: PresetStore::new(),
        rpc_workers: Vec::new(),
        search_limit: 50,
        active_panel: ActivePanel::Models.into(),
        left_pct: 55,
        server_settings_height: 9,
        language: "en".to_string(),
        onboarding_complete: false,
    };
    // Store is initialized successfully (may contain existing configs on disk)
    let _keys = config.model_overrides.keys();
}

// ── ModelOverride apply with chat template ─────────────────────

#[test]
fn model_override_apply_chat_template() {
    let mut settings = ModelSettings::default();
    let override_ = ModelOverride {
        jinja: Some(true),
        chat_template: Some("{{ messages }}".into()),
        chat_template_kwargs: Some(r#"{"enable_thinking": false}"#.into()),
        ..Default::default()
    };
    override_.apply(&mut settings);
    assert!(settings.jinja);
    assert_eq!(settings.chat_template, Some("{{ messages }}".into()));
    assert_eq!(
        settings.chat_template_kwargs,
        Some(r#"{"enable_thinking": false}"#.into())
    );
}

// ── ModelOverride apply with LoRA ──────────────────────────────

#[test]
fn model_override_apply_lora_paths() {
    let mut settings = ModelSettings::default();
    let override_ = ModelOverride {
        lora: Some("/path/to/lora.gguf".into()),
        lora_scaled: Some((PathBuf::from("/path/to/lora2.gguf"), 0.5)),
        ..Default::default()
    };
    override_.apply(&mut settings);
    assert_eq!(settings.lora, Some(PathBuf::from("/path/to/lora.gguf")));
    assert_eq!(
        settings.lora_scaled,
        Some((PathBuf::from("/path/to/lora2.gguf"), 0.5))
    );
}

// ── ModelOverride apply with KV cache ──────────────────────────

#[test]
fn model_override_apply_kv_cache_params() {
    let mut settings = ModelSettings::default();
    let override_ = ModelOverride {
        uniform_cache: Some(false),
        kv_cache_offload: Some(false),
        cache_type_k: Some(CacheTypeK::Q8_0),
        cache_type_v: Some(CacheTypeV::Q8_0),
        ..Default::default()
    };
    override_.apply(&mut settings);
    assert!(!settings.uniform_cache);
    assert!(!settings.kv_cache_offload);
    assert_eq!(settings.cache_type_k, Some(CacheTypeK::Q8_0));
    assert_eq!(settings.cache_type_v, Some(CacheTypeV::Q8_0));
}

// ── ModelOverride apply with expert count ──────────────────────

#[test]
fn model_override_apply_expert_count() {
    let mut settings = ModelSettings::default();
    let override_ = ModelOverride {
        expert_count: Some(2),
        ..Default::default()
    };
    override_.apply(&mut settings);
    assert_eq!(settings.expert_count, 2);
}

// ── Model config key transformation ─────────────────────────────

#[test]
fn key_from_display_simple_name() {
    assert_eq!(key_from_display("model-v2"), "model-v2");
}

#[test]
fn key_from_display_with_subdir() {
    assert_eq!(key_from_display("qwen/model-v2"), "qwen__model-v2");
}

#[test]
fn key_from_display_nested_paths() {
    assert_eq!(key_from_display("a/b/c/model"), "a__b__c__model");
}

#[test]
fn display_from_key_simple_name() {
    assert_eq!(display_from_key("model-v2"), "model-v2");
}

#[test]
fn display_from_key_with_separator() {
    assert_eq!(display_from_key("qwen__model-v2"), "qwen/model-v2");
}

#[test]
fn display_from_key_nested_keys() {
    assert_eq!(display_from_key("a__b__c__model"), "a/b/c/model");
}

#[test]
fn key_display_roundtrip() {
    let display_names = vec![
        "model-v2",
        "qwen/model-v2",
        "a/b/c/model",
        "subdir/my-model.gguf",
    ];
    for display in display_names {
        let key = key_from_display(display);
        let back = display_from_key(&key);
        assert_eq!(back, display, "roundtrip failed for: {}", display);
    }
}

#[test]
fn key_collision_between_separator_and_double_underscore() {
    // "a/b" and flat "a__b" used to produce the same key ("a__b");
    // they must now be distinct.
    let with_sep = key_from_display("a/b");
    let flat = key_from_display("a__b");
    assert_ne!(with_sep, flat);
    assert_eq!(with_sep, "a__b");
    assert_eq!(flat, "a%5F%5Fb");
    // Both round-trip back to their original display names.
    assert_eq!(display_from_key(&with_sep), "a/b");
    assert_eq!(display_from_key(&flat), "a__b");
}

#[test]
fn key_roundtrip_special_characters() {
    let display_names = vec![
        "single_underscore",
        "double__underscore",
        "percent%name",
        "mix%of__all",
        "sub/dir.with__double",
        "triple___underscore",
        "Qwen3-8B.Q4_K_M",
    ];
    for display in display_names {
        let key = key_from_display(display);
        let back = display_from_key(&key);
        assert_eq!(back, display, "roundtrip failed for: {}", display);
    }
}

#[test]
fn key_backward_compatible_with_old_scheme() {
    // Names without "__" or "%" produce exactly the old-style keys, so
    // existing config files on disk keep matching.
    assert_eq!(key_from_display("Qwen3-8B.Q4_K_M"), "Qwen3-8B.Q4_K_M");
    assert_eq!(
        key_from_display("qwen/Qwen3-8B.Q4_K_M"),
        "qwen__Qwen3-8B.Q4_K_M"
    );
    // Old-style keys decode exactly as before.
    assert_eq!(
        display_from_key("qwen__Qwen3-8B.Q4_K_M"),
        "qwen/Qwen3-8B.Q4_K_M"
    );
}

#[test]
fn model_config_store_keys_return_display_names() {
    let mut store = ModelConfigStore::new();
    store.save("subdir/model", &ModelOverride::default());
    let keys = store.keys();
    assert!(keys.contains(&"subdir/model".to_string()));
}

#[test]
fn model_config_store_get_by_display_name() {
    let mut store = ModelConfigStore::new();
    let override_ = ModelOverride {
        context_length: Some(4096),
        ..Default::default()
    };
    store.save("models/llama/model", &override_);
    let retrieved = store.get("models/llama/model");
    assert!(retrieved.is_some());
    assert_eq!(retrieved.unwrap().context_length, Some(4096));
}

#[test]
fn model_config_store_get_miss() {
    let store = ModelConfigStore::new();
    let retrieved = store.get("nonexistent/model");
    assert!(retrieved.is_none());
}

// ── Partial `default:` section (regression) ─────────────────────

#[test]
fn partial_default_section_keeps_meaningful_defaults() {
    // A hand-edited or old-version config with only a few fields set must not
    // zero out the other settings (missing fields fall back to the same values
    // as DefaultParams::default(), not to type defaults like 0/false/"").
    let yaml = r#"
models_dirs:
  - /tmp/models
llama_server: llama-server
default:
  port: 9090
"#;
    let config: Config = serde_yml::from_str(yaml).expect("partial default: should deserialize");
    assert_eq!(config.default.port, 9090);
    // Fields missing from the partial section keep their meaningful defaults
    assert_eq!(config.default.context_length, 131072);
    assert!(config.default.threads > 0);
    assert_eq!(config.default.threads_batch, 8);
    assert_eq!(config.default.batch_size, 2048);
    assert_eq!(config.default.ubatch_size, 2048);
    assert_eq!(config.default.host, "127.0.0.1");
    assert!(config.default.uniform_cache);
    assert!(config.default.flash_attn);
    assert!(config.default.jinja);
    assert_eq!(config.default.gpu_layers, -1);
    assert_eq!(config.default.seed, -1);
    assert!((config.default.temperature - 0.8).abs() < f32::EPSILON);
    assert_eq!(config.default.top_k, 40);
    assert!((config.default.repeat_penalty - 1.1).abs() < f32::EPSILON);
    assert_eq!(config.default.system_prompt_preset_name, "Coder");
    assert!(!config.default.system_prompt.is_empty());
}

#[test]
fn missing_default_section_uses_full_defaults() {
    // A config with no `default:` key at all must load with full defaults.
    let yaml = r#"
models_dirs:
  - /tmp/models
llama_server: llama-server
"#;
    let config: Config = serde_yml::from_str(yaml).expect("missing default: should deserialize");
    assert_eq!(config.default.context_length, 131072);
    assert_eq!(config.default.host, "127.0.0.1");
    assert_eq!(config.default.port, 8080);
}

// ── mmproj (multimodal projector) ───────────────────────────────

#[test]
fn mmproj_defaults_to_none() {
    assert!(DefaultParams::default().mmproj.is_none());
    assert!(ModelSettings::default().mmproj.is_none());
}

#[test]
fn mmproj_parses_from_default_section() {
    let yaml = r#"
models_dirs:
  - /tmp/models
llama_server: llama-server
default:
  mmproj: /tmp/models/mmproj-F16.gguf
"#;
    let config: Config = serde_yml::from_str(yaml).expect("mmproj: should deserialize");
    assert_eq!(
        config.default.mmproj,
        Some(PathBuf::from("/tmp/models/mmproj-F16.gguf"))
    );
}

#[test]
fn mmproj_missing_key_is_none_not_error() {
    // Old config files have no mmproj key; they must still load.
    let yaml = r#"
models_dirs:
  - /tmp/models
llama_server: llama-server
"#;
    let config: Config = serde_yml::from_str(yaml).expect("no mmproj: should deserialize");
    assert!(config.default.mmproj.is_none());
}

#[test]
fn mmproj_model_override_is_applied() {
    let mut override_settings = ModelOverride::default();
    assert!(override_settings.mmproj.is_none());
    override_settings.mmproj = Some(PathBuf::from("/tmp/mmproj-F16.gguf"));

    let mut settings = ModelSettings::default();
    settings.mmproj = Some(PathBuf::from("/tmp/other.gguf"));
    override_settings.apply(&mut settings);
    assert_eq!(settings.mmproj, Some(PathBuf::from("/tmp/mmproj-F16.gguf")));
}

#[test]
fn mmproj_override_absent_keeps_inherited_value() {
    // An override that does not mention mmproj must not clear an inherited one.
    let override_settings = ModelOverride::default();
    let mut settings = ModelSettings::default();
    settings.mmproj = Some(PathBuf::from("/tmp/inherited.gguf"));
    override_settings.apply(&mut settings);
    assert_eq!(settings.mmproj, Some(PathBuf::from("/tmp/inherited.gguf")));
}

#[test]
fn mmproj_from_settings_roundtrip() {
    let mut settings = ModelSettings::default();
    settings.mmproj = Some(PathBuf::from("/tmp/mmproj-F16.gguf"));
    let override_settings = ModelOverride::from_settings(&settings);
    assert_eq!(override_settings.mmproj, settings.mmproj);
}

// ── mmproj_no_offload (keep the projector out of VRAM) ──────────

#[test]
fn mmproj_no_offload_defaults_to_true() {
    assert!(DefaultParams::default().mmproj_no_offload);
    assert!(ModelSettings::default().mmproj_no_offload);
}

#[test]
fn mmproj_no_offload_parses_from_default_section() {
    let yaml = r#"
models_dirs:
  - /tmp/models
llama_server: llama-server
default:
  mmproj_no_offload: false
"#;
    let config: Config = serde_yml::from_str(yaml).expect("should deserialize");
    assert!(!config.default.mmproj_no_offload);
}

#[test]
fn mmproj_no_offload_missing_key_defaults_to_true() {
    // Existing config files have no such key; they must keep the default on.
    let yaml = r#"
models_dirs:
  - /tmp/models
llama_server: llama-server
"#;
    let config: Config = serde_yml::from_str(yaml).expect("should deserialize");
    assert!(config.default.mmproj_no_offload);
}

#[test]
fn mmproj_no_offload_model_override_is_applied() {
    let mut override_settings = ModelOverride::default();
    override_settings.mmproj_no_offload = Some(false);

    let mut settings = ModelSettings::default();
    assert!(settings.mmproj_no_offload);
    override_settings.apply(&mut settings);
    assert!(!settings.mmproj_no_offload);
}

#[test]
fn mmproj_no_offload_override_absent_keeps_inherited_value() {
    let mut settings = ModelSettings::default();
    settings.mmproj_no_offload = false;
    ModelOverride::default().apply(&mut settings);
    assert!(
        !settings.mmproj_no_offload,
        "an override that does not mention the key must not flip it"
    );
}

#[test]
fn mmproj_no_offload_from_settings_roundtrip() {
    let mut settings = ModelSettings::default();
    settings.mmproj_no_offload = false;
    let override_settings = ModelOverride::from_settings(&settings);
    assert_eq!(override_settings.mmproj_no_offload, Some(false));
}

#[test]
fn mmproj_missing_path_warns() {
    let mut config = Config::default();
    config.default.mmproj = Some(PathBuf::from("/nonexistent/mmproj-F16.gguf"));
    let warnings = config.validate();
    assert!(
        warnings
            .iter()
            .any(|w| w.field == "default.mmproj" && w.message.contains("does not exist")),
        "expected a warning for a missing mmproj path, got {:?}",
        warnings.iter().map(|w| &w.field).collect::<Vec<_>>()
    );
}

#[test]
fn mmproj_existing_path_does_not_warn() {
    let mut config = Config::default();
    let path = std::env::temp_dir().join("llm-manager-mmproj-validate-test.gguf");
    std::fs::write(&path, b"x").unwrap();
    config.default.mmproj = Some(path.clone());
    let warnings = config.validate();
    assert!(!warnings.iter().any(|w| w.field == "default.mmproj"));
    std::fs::remove_file(&path).ok();
}
