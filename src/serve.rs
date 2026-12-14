use std::io::{IsTerminal, Write};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitStatus;
use std::sync::{Arc, Mutex, RwLock};

use anyhow::{Context, Result};
use tokio::io::AsyncBufReadExt;
use tokio::io::BufReader;
use tokio::select;
use tokio::signal;
use tracing::{error, info};

use crate::backend::server;
use crate::backend::server_logs;
use crate::backend::tls;
use crate::config::Config;
use crate::models::{DiscoveredModel, WsMetrics};

/// Strip the matching models-directory prefix from a model path, returning
/// the relative path (display name). Tries every configured models dir, not
/// just the first, so models in any configured directory are found.
fn relative_model_path(model_path: &std::path::Path, config: &Config) -> Option<String> {
    for dir in &config.models_dirs {
        if let Ok(rel) = model_path.strip_prefix(dir)
            && let Some(s) = rel.to_str()
            && !s.is_empty()
        {
            return Some(s.to_string());
        }
    }
    None
}

/// Auto-detect the per-model config file path from the model path.
/// Looks in ~/.config/llm-manager/models/<key>.yaml where key is derived
/// from the model's display_name (path relative to model directory).
fn auto_detect_model_config(model_path: &std::path::Path, config: &Config) -> Option<PathBuf> {
    let display_name = relative_model_path(model_path, config)?;

    let key = crate::config::key_from_display(&display_name);
    let config_dir = crate::config::config_base_dir()
        .join("llm-manager")
        .join("models")
        .join(format!("{}.yaml", key));

    if config_dir.exists() {
        Some(config_dir)
    } else {
        None
    }
}

/// Parse a line of user input from the model picker into a 1-based index.
///
/// Empty input selects the default (first model). Non-numeric input or a
/// number outside `1..=count` is rejected (`None`) so the caller can
/// re-prompt.
fn parse_picker_input(input: &str, count: usize) -> Option<usize> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Some(1);
    }
    let n: usize = trimmed.parse().ok()?;
    (1..=count).contains(&n).then_some(n)
}

/// Interactive "easy mode" model selection for serve mode.
///
/// Discovers models in the configured models directories with the same rules
/// as the TUI (recursive `.gguf` scan, projector files excluded). A single
/// model is served directly; otherwise the user picks one by number. The
/// selected model's settings are then loaded by `serve_model` as usual.
fn pick_model_interactively(config: &Config) -> Result<PathBuf> {
    let models = crate::tui::app::App::discover_models(&config.models_dirs, &[], &[]);

    if models.is_empty() {
        let dirs = config
            .models_dirs
            .iter()
            .map(|d| d.display().to_string())
            .collect::<Vec<_>>()
            .join(", ");
        anyhow::bail!(crate::t_fmt!("serve.pick.none", dirs));
    }

    if models.len() == 1 {
        let model = &models[0];
        println!(
            "{}",
            crate::t_fmt!("serve.pick.single", model.display_name.clone())
        );
        return Ok(model.path.clone());
    }

    if !std::io::stdin().is_terminal() {
        anyhow::bail!(crate::t!("serve.pick.no_terminal"));
    }

    println!("{}", crate::t!("serve.pick.title"));
    for (i, model) in models.iter().enumerate() {
        println!(
            "  [{}] {} ({})",
            i + 1,
            model.display_name,
            crate::tui::format_size(model.file_size)
        );
    }

    let count = models.len();
    loop {
        print!("{}", crate::t_fmt!("serve.pick.prompt", count.to_string()));
        let _ = std::io::stdout().flush();

        let mut input = String::new();
        // A blocking read is fine here: the picker runs before llama-server
        // starts and no other task needs the runtime thread meanwhile.
        match std::io::stdin().read_line(&mut input) {
            Ok(0) => anyhow::bail!(crate::t!("serve.pick.eof")),
            Ok(_) => {}
            Err(e) => anyhow::bail!("Failed to read model selection: {}", e),
        }

        if let Some(idx) = parse_picker_input(&input, count) {
            return Ok(models[idx - 1].path.clone());
        }
        println!("{}", crate::t_fmt!("serve.pick.invalid", count.to_string()));
    }
}

#[derive(Default)]
pub struct ServeOptions {
    /// Path to the model GGUF. `None` triggers the interactive model picker
    /// ("easy mode"): the model is chosen from the configured models dirs.
    pub model_path: Option<String>,
    pub profile_name: Option<String>,
    pub config_path: Option<String>,
    pub model_config_path: Option<String>,
    pub api_port: Option<u16>,
    pub api_key: Option<String>,
    pub ws_enable: bool,
    pub ws_port: Option<u16>,
    pub backend_binary: Option<String>,
    pub host: Option<String>,
    pub tls_enable: bool,
    pub tls_cert: Option<String>,
    pub tls_key: Option<String>,
    pub log_file: Option<String>,
    /// Explicit `--mmproj` path; overrides whatever the config resolves to.
    pub mmproj: Option<String>,
    /// Keep the projector out of VRAM (`--no-mmproj-offload`). `None` = keep
    /// whatever the config resolves to; `Some(_)` overrides it.
    pub mmproj_no_offload: Option<bool>,
}

async fn start_metrics_polling_task(
    effective_ctx: u32,
    mut log_metrics_rx: tokio::sync::mpsc::Receiver<server_logs::ServerLogMetrics>,
    host: String,
    port: u16,
    pid: u32,
    model_name: String,
    settings: crate::models::ModelSettings,
    cmd_display: String,
    tx: tokio::sync::broadcast::Sender<WsMetrics>,
    shutdown_rx: tokio::sync::watch::Receiver<bool>,
) {
    let mut last_log_metrics = server_logs::ServerLogMetrics::default();
    let mut consecutive_failures: u32 = 0;
    let max_failures: u32 = 15;

    loop {
        // Check shutdown first
        if *shutdown_rx.borrow() {
            break;
        }

        // Drain any pending log metrics (same as TUI tick_metrics draining metrics_rx)
        while let Ok(metrics) = log_metrics_rx.try_recv() {
            last_log_metrics = metrics;
        }

        let m = match tokio::time::timeout(
            std::time::Duration::from_secs(3),
            server::get_metrics(&host, port, None, Some(pid)),
        )
        .await
        {
            Ok(Ok(metrics)) => {
                consecutive_failures = 0;
                metrics
            }
            Ok(Err(_)) | Err(_) => {
                consecutive_failures += 1;
                if consecutive_failures >= max_failures {
                    tracing::warn!(
                        "Metrics polling aborted after {} consecutive failures (server likely dead)",
                        max_failures
                    );
                    break;
                }
                if consecutive_failures % 5 == 1 {
                    tracing::warn!(
                        "Metrics polling: server unreachable (attempt {}/{})",
                        consecutive_failures,
                        max_failures
                    );
                }
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                continue;
            }
        };

        let state = "loaded";
        let mut ws_metrics =
            WsMetrics::from_metrics(&m, &model_name, state, &settings, Some(&cmd_display));
        // Override ctx_max with effective context length (context_length * rope_scale),
        // matching the TUI's tick_metrics() behavior.
        if effective_ctx > 0 {
            ws_metrics.ctx_max = effective_ctx;
        }
        // Calculate latency per token from tps (matching TUI async_ops.rs:733)
        if m.tps > 0.0 {
            ws_metrics.latency_per_token_ms = 1000.0 / m.tps;
        }

        // Apply log-parsed values (always, matching TUI async_ops.rs:522-529).
        // Log values are always available during generation; API may return 0.
        if let Some(v) = last_log_metrics.ctx_used {
            ws_metrics.ctx_used = v;
        }
        if let Some(v) = last_log_metrics.decoded_tokens {
            ws_metrics.decoded_tokens = v;
        }
        if let Some(v) = last_log_metrics.gen_tps {
            ws_metrics.gen_tps = v;
            // gen_tps is live during generation; override latency with it.
            if v > 0.0 {
                ws_metrics.latency_per_token_ms = 1000.0 / v;
            }
        }
        // Prompt metrics always come from logs (not in /metrics API)
        if let Some(v) = last_log_metrics.prompt_tokens {
            ws_metrics.prompt_tokens = v;
        }
        // Live context occupancy wins over both the start-up snapshot and the
        // log-derived value: /metrics exposes no KV-cache gauge on current
        // llama-server builds. Ignored when the server runs with --no-slots.
        if let Ok(slot) = server::get_slot_context(&host, port).await {
            ws_metrics.ctx_used = slot.used;
            ws_metrics.ctx_max = slot.max;
        }
        if let Some(v) = last_log_metrics.prompt_progress {
            ws_metrics.prompt_progress = v;
        }
        if let Some(v) = last_log_metrics.prompt_elapsed_ms {
            ws_metrics.prompt_elapsed_ms = v;
        }
        if let Some(v) = last_log_metrics.prompt_tps_eval {
            ws_metrics.prompt_tps_eval = v;
        }

        if let Err(e) = tx.send(ws_metrics) {
            tracing::debug!("Failed to send metrics to broadcast channel: {e}");
        }

        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    }
}

/// Serve a model using the llama-server binary, applying all settings from config.yaml.
///
/// This is a standalone CLI command (llm-manager serve) that:
/// 1. Loads config (same config.yaml as the TUI)
/// 2. Resolves the model path
/// 3. Fetches settings from config overrides, profiles, and defaults
/// 4. Builds and spawns the llama-server command
/// 5. Optionally starts an API proxy server on a separate port
/// 6. Streams output to stdout/stderr until killed
///
/// Usage:
///   llm-manager serve --model /path/to/model.gguf [--profile qwen] [--config /path/to/config.yaml]
///   llm-manager serve --model model.gguf --api-port 49222 --api-key secret
pub async fn serve_model(opts: ServeOptions) -> Result<()> {
    // Load config from explicit path or default location
    let config = match opts.config_path.as_deref() {
        Some(p) => {
            let path = PathBuf::from(p);
            Config::load_from(path).map_err(|e| anyhow::anyhow!("Failed to load config: {}", e))?
        }
        None => Config::load().map_err(|e| anyhow::anyhow!("Failed to load config: {}", e))?,
    };

    // Serve-mode UI strings follow the configured language (same as the TUI).
    crate::tui::i18n::set_language(&config.language);

    // Resolve model path: explicit --model value, or the interactive picker
    let model_path = match opts.model_path.as_deref() {
        Some(p) => PathBuf::from(p),
        None => pick_model_interactively(&config)?,
    };

    // Check for broken symlinks first
    if let Ok(metadata) = model_path.symlink_metadata()
        && metadata.file_type().is_symlink()
        && !model_path.exists()
    {
        let target = std::fs::read_link(&model_path).unwrap_or_default();
        let msg = format!(
            "Model file is a broken symlink: {}\n  Symlink points to: {}\n  The target does not exist. Fix the symlink or use the actual file.",
            model_path.display(),
            target.display()
        );
        return Err(anyhow::Error::msg(msg));
    }

    if !model_path.exists() {
        // Check if parent directory exists
        if let Some(parent) = model_path.parent()
            && !parent.exists()
        {
            let msg = format!(
                "Model file not found: {}\n  Parent directory does not exist: {}",
                model_path.display(),
                parent.display()
            );
            return Err(anyhow::Error::msg(msg));
        }
        let msg = format!("Model file not found: {}", model_path.display());
        return Err(anyhow::Error::msg(msg));
    }

    if !model_path.extension().map(|e| e == "gguf").unwrap_or(false) {
        let msg = format!("Model file must be a .gguf file: {}", model_path.display());
        return Err(anyhow::Error::msg(msg));
    }

    // A projector file is an attachment, not a model: it has no standalone
    // weights and llama-server refuses to load it as the main model.
    if let Some(name) = model_path.file_name().and_then(|n| n.to_str())
        && crate::models::is_mmproj_filename(name)
    {
        let msg = format!(
            "{} is a multimodal projector, not a model.\n  Pass it with --mmproj instead of --model, or serve the main model GGUF it belongs to.",
            model_path.display()
        );
        return Err(anyhow::Error::msg(msg));
    }

    let name = model_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let display_name = relative_model_path(&model_path, &config).unwrap_or_else(|| name.clone());

    let model = DiscoveredModel {
        path: model_path.clone(),
        name: name.clone(),
        file_size: std::fs::metadata(&model_path).map(|m| m.len()).unwrap_or(0),
        display_name: display_name.clone(),
        pipeline_tag: None,
        capabilities: vec![],
    };

    // Build settings: start with defaults, apply model override, then profile override
    tracing::info!("Model display_name for config lookup: {}", display_name);
    tracing::info!(
        "Available model config keys: {:?}",
        config.model_overrides.keys()
    );
    let mut settings = config.resolve_settings(Some(&display_name), opts.profile_name.as_deref());

    // Apply model config file override: explicit path or auto-detected
    let model_config_path = opts.model_config_path.clone().or_else(|| {
        auto_detect_model_config(&model_path, &config).map(|p| p.to_string_lossy().to_string())
    });

    if let Some(ref model_config_path) = model_config_path {
        let model_config_path = PathBuf::from(model_config_path);
        if model_config_path.exists() {
            let content = std::fs::read_to_string(&model_config_path).map_err(|e| {
                anyhow::anyhow!(
                    "Failed to read model config {}: {}",
                    model_config_path.display(),
                    e
                )
            })?;
            let model_override: crate::config::ModelOverride = serde_yml::from_str(&content)
                .map_err(|e| {
                    anyhow::anyhow!(
                        "Failed to parse model config {}: {}",
                        model_config_path.display(),
                        e
                    )
                })?;
            model_override.apply(&mut settings);
            tracing::info!("Applied model config from: {}", model_config_path.display());
        } else {
            anyhow::bail!(
                "Model config file not found: {}",
                model_config_path.display()
            );
        }
    }

    // Multimodal projector: CLI flag wins over config/model-override values.
    if let Some(ref mmproj) = opts.mmproj {
        let path = PathBuf::from(mmproj);
        if !path.exists() {
            anyhow::bail!("mmproj file not found: {}", path.display());
        }
        if !path.extension().map(|e| e == "gguf").unwrap_or(false) {
            anyhow::bail!("mmproj file must be a .gguf file: {}", path.display());
        }
        tracing::info!("Using mmproj: {}", path.display());
        settings.mmproj = Some(path);
    }

    // Projector offload: CLI flag wins over the config, like --mmproj. Absent
    // flag leaves the resolved config value alone.
    if let Some(no_offload) = opts.mmproj_no_offload {
        settings.mmproj_no_offload = no_offload;
    }

    // Auto-enable MTP if supported by model and not explicitly enabled in config
    if settings.spec_type.is_empty()
        && let Ok(meta) = crate::models::GgufMetadata::from_path(&model_path)
        && meta.arch == "mtp"
    {
        tracing::info!("Auto-enabling MTP (Multi-Token Prediction) for model");
        settings.spec_type = "draft-mtp".to_string();
        if settings.draft_tokens == 0 {
            settings.draft_tokens = meta.draft_tokens;
        }
    }

    // WebSocket settings: CLI flags take precedence, then config.yaml
    let ws_enable = opts.ws_enable || config.default.ws_server_enabled;
    let ws_port = opts.ws_port.unwrap_or(config.default.ws_server_port);
    let ws_auth: Option<String> = opts.api_key.clone();

    // TLS settings: CLI flags take precedence, then config.yaml
    let tls_enable = opts.tls_enable || config.default.server_tls_enabled;
    let tls_cert = opts.tls_cert.or(config.default.server_tls_cert.clone());
    let tls_key = opts.tls_key.or(config.default.server_tls_key.clone());

    let tls_config = if tls_enable || (tls_cert.is_some() && tls_key.is_some()) {
        let (cert_path, key_path) = if let Some(cert) = &tls_cert {
            match &tls_key {
                Some(key) => {
                    tls::validate_tls_path(cert).map_err(|e| anyhow::anyhow!("TLS: {}", e))?;
                    tls::validate_tls_path(key).map_err(|e| anyhow::anyhow!("TLS: {}", e))?;
                    (cert.clone(), key.clone())
                }
                None => {
                    return Err(anyhow::anyhow!(
                        "TLS key is required when TLS certificate is provided"
                    ));
                }
            }
        } else {
            let (cert, key) =
                tls::ensure_tls_certs(&settings.host).map_err(|e| anyhow::anyhow!("TLS: {}", e))?;
            (
                cert.to_string_lossy().to_string(),
                key.to_string_lossy().to_string(),
            )
        };
        let tls_cfg = tls::load_tls_config(&cert_path, &key_path)
            .await
            .map_err(|e| anyhow::anyhow!("TLS: {}", e))?;
        Some(tls_cfg)
    } else {
        None
    };

    if tls_config.is_some() {
        info!("TLS enabled for WebSocket dashboard and API server");
    }

    // CLI host override
    if let Some(h) = &opts.host {
        settings.host = h.to_string();
    }

    info!("Serving model: {}", model.display_name);
    let layers_str = match settings.gpu_layers_mode {
        crate::models::GpuLayersMode::Auto => "auto".to_string(),
        crate::models::GpuLayersMode::Specific(n) => n.to_string(),
        crate::models::GpuLayersMode::All => "all".to_string(),
    };
    info!(
        "Settings: {} threads, {} layers, {} context",
        settings.threads, layers_str, settings.context_length
    );

    // Trace backend binary selection
    let active_version = settings.get_active_backend_version();
    let version_display = settings.get_active_backend_version_display();
    info!(
        "Backend: {}, version config: {:?} (display: {})",
        settings.backend, active_version, version_display
    );
    if let Some(ref cpu_ver) = settings.llama_cpp_version_cpu {
        info!("  llama_cpp_version_cpu = {}", cpu_ver);
    }
    if let Some(ref cuda_ver) = settings.llama_cpp_version_cuda {
        info!("  llama_cpp_version_cuda = {}", cuda_ver);
    }

    if ws_enable {
        let auth_info = if ws_auth.is_some() {
            " (auth: ***)"
        } else {
            ""
        };
        info!(
            "WebSocket dashboard enabled on port {}{}",
            ws_port, auth_info
        );
    }

    // Resolve the backend binary (downloads if needed)
    let binary = if let Some(path) = &opts.backend_binary {
        let binary_path = PathBuf::from(path);
        if !binary_path.exists() {
            anyhow::bail!("Backend binary not found: {}", binary_path.display());
        }
        info!("Using custom backend binary: {}", binary_path.display());
        binary_path
    } else {
        let version_param = settings.get_active_backend_version().map(|s| s.as_str());
        info!(
            "Resolving backend binary: backend={}, version_param={:?}",
            settings.backend, version_param
        );
        match crate::backend::hub::resolve_backend_binary(
            settings.backend,
            version_param,
            settings.llama_cpp_strix_halo_rocm.as_deref(),
            None,
            None,
        )
        .await
        {
            Ok(path) => {
                info!("Resolved binary path: {}", path.display());
                if !path.exists() {
                    anyhow::bail!("llama-server binary not found at: {}", path.display());
                }
                path
            }
            Err(e) => anyhow::bail!("Failed to resolve backend binary: {}", e),
        }
    };
    info!(
        "Using llama-server: {} (backend: {})",
        binary.display(),
        settings.backend
    );

    // Build the server command
    let (mut cmd, cmd_display) = server::build_server_cmd(
        &binary,
        Some(&model),
        &settings,
        &config,
        config.default.server_mode,
        config.default.router_max_models,
        opts.model_config_path.is_some(),
    );

    // Set LD_LIBRARY_PATH so the binary can find its shared libraries
    let bin_dir = binary.parent().context(
        "Backend binary path has no parent directory. Use a full path for --backend-binary.",
    )?;
    if let Ok(current) = std::env::var("LD_LIBRARY_PATH") {
        cmd.env(
            "LD_LIBRARY_PATH",
            format!("{}:{}", bin_dir.display(), current),
        );
    } else {
        cmd.env("LD_LIBRARY_PATH", bin_dir);
    }

    // Spawn the process with piped stdout for log parsing (same as TUI).
    info!("Command: {}", cmd_display);

    let log_file_path = opts.log_file.clone();
    let mut child = cmd
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::inherit())
        .spawn()
        .context(format!("Failed to spawn llama-server.\n\n  Command that was attempted:\n    {}\n\n  Check that the binary exists and is executable.", cmd_display))?;

    info!("llama-server started (pid={})", child.id().unwrap_or(0));
    info!("Press Ctrl+C to stop the server");

    let server_pid = child.id().unwrap_or(0);

    // Capture stdout for log parsing (same mechanism as TUI tick_server_logs).
    // This enables all 7 metrics tracking via log line parsing when /metrics API returns 0.
    let stdout = child.stdout.take().expect("stdout should be piped");
    let (stdout_tx, mut stdout_rx) = tokio::sync::mpsc::channel::<String>(100);
    let (api_stdout_tx, api_stdout_rx) = tokio::sync::mpsc::channel::<String>(1000);
    let (log_metrics_tx, log_metrics_rx) =
        tokio::sync::mpsc::channel::<server_logs::ServerLogMetrics>(10);

    // Tee stdout to terminal and log file (if configured), while also sending to parser.
    let log_reader_handle = tokio::spawn(async move {
        let reader = BufReader::new(stdout);
        let mut lines = reader.lines();
        let mut log_file_handle = if let Some(path) = &log_file_path {
            let path = PathBuf::from(path);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).ok();
            }
            Some(
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path)
                    .expect("Failed to open log file for llama-server output"),
            )
        } else {
            None
        };

        let write_to_terminal = log_file_path.is_none();
        let mut term = if write_to_terminal {
            Some(std::io::stdout())
        } else {
            None
        };
        while let Ok(Some(line)) = lines.next_line().await {
            // Send to API proxy channel (for /api/status metrics).
            // try_send: drop lines when the API side is not draining /api/status,
            // so the bounded channel never backs up the log reader.
            let _ = api_stdout_tx.try_send(line.clone());

            // Write to terminal only when --log-file is not used
            if let Some(ref mut term) = term {
                let _ = writeln!(term, "{}", line);
                let _ = term.flush();
            }

            // Write to log file if configured
            if let Some(ref mut file) = log_file_handle {
                let _ = writeln!(file, "{}", line);
                let _ = file.flush();
            }

            // Send to parser channel, consuming the owned line String
            if stdout_tx.send(line).await.is_err() {
                break;
            }
        }
    });

    // Optionally start the API proxy server
    let (api_done_tx, api_done_rx) = tokio::sync::oneshot::channel::<Result<(), String>>();
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let mut api_server_handle = if let Some(port) = opts.api_port {
        let host_str = &settings.host;
        let addr: SocketAddr = match format!("{}:{}", host_str, port).parse() {
            Ok(addr) => addr,
            Err(_) => {
                // Not a plain "ip:port": hostname (e.g. "localhost") or
                // unbracketed IPv6. Resolve to a concrete address.
                match tokio::net::lookup_host((host_str.as_str(), port)).await {
                    Ok(mut addrs) => match addrs.next() {
                        Some(a) => a,
                        None => {
                            // Don't orphan llama-server on a bad bind address
                            let _ = child.kill().await;
                            let _ = child.wait().await;
                            return Err(anyhow::anyhow!(
                                "Could not resolve host '{}' for API bind address",
                                host_str
                            ));
                        }
                    },
                    Err(e) => {
                        // Don't orphan llama-server on a bad bind address
                        let _ = child.kill().await;
                        let _ = child.wait().await;
                        return Err(anyhow::anyhow!(
                            "Invalid API bind address {}:{}: {}",
                            host_str,
                            port,
                            e
                        ));
                    }
                }
            }
        };
        let model_name = model.display_name.clone();
        let server_port = settings.port;
        let api_key_clone = opts.api_key.clone();
        let shutdown_rx_for_api = shutdown_rx.clone();
        let host_clone = host_str.clone();
        let tls_for_api = tls_config.clone();
        let preset_name = settings.system_prompt_preset_name.clone();
        let web_search_config = Arc::new(RwLock::new(crate::serve_api::WebSearchConfig {
            engine: settings.web_search_engine.clone(),
            engine_url: settings.web_search_engine_url.clone(),
            enabled: config.default.web_search_enabled,
            api_key: config.default.web_search_api_key.clone(),
            memory_enabled: config.default.memory_enabled,
        }));
        let log_cb = Arc::new(std::sync::Mutex::new(None));
        let log_cb_clone = log_cb.clone();
        let api_log_rx = Some(Arc::new(std::sync::Mutex::new(api_stdout_rx)));
        let ws_port_for_api = if ws_enable { ws_port } else { 0 };
        let ws_auth_for_api = if ws_enable { ws_auth.clone() } else { None };
        let effective_ctx_for_api = if settings.rope_yarn_enabled && settings.rope_scale > 1.0 {
            (settings.context_length as f32 * settings.rope_scale) as u32
        } else {
            settings.context_length
        };
        let chat_ui_for_api = config.default.chat_ui_enabled;
        let transfer_for_api = config.default.api_transfer_enabled;
        let handle = tokio::spawn(async move {
            let result = crate::serve_api::start_api_server(crate::serve_api::StartApiOptions {
                addr,
                api_key: api_key_clone,
                server_port,
                model_name,
                pid: server_pid,
                shutdown_rx: shutdown_rx_for_api,
                host: host_clone,
                tls_config: tls_for_api,
                system_prompt_preset_name: preset_name,
                web_search_config,
                log_callback: log_cb_clone,
                log_rx: api_log_rx,
                ws_port: ws_port_for_api,
                ws_auth: ws_auth_for_api,
                effective_ctx: effective_ctx_for_api,
                chat_ui_enabled: chat_ui_for_api,
                transfer_enabled: transfer_for_api,
                speed_tracker: Arc::new(Mutex::new(crate::serve_api::StreamSpeedTracker::default())),
            })
            .await;
            let _ = api_done_tx.send(result.map_err(|e| e.to_string()));
        });
        let api_protocol = if tls_config.is_some() {
            "https"
        } else {
            "http"
        };
        info!(
            "API proxy started on {api_protocol}://{}:{}",
            host_str, port
        );
        Some((handle, api_done_rx, shutdown_tx))
    } else {
        None
    };

    // Start WebSocket dashboard server
    let (ws_shutdown_tx, ws_shutdown_rx) = tokio::sync::watch::channel(false);
    let ws_server_handle = if ws_enable {
        let (tx, rx) = tokio::sync::broadcast::channel(64);
        let ws_rx = std::sync::Arc::new(rx);
        let host_str = &settings.host;
        let handle = match crate::backend::ws_server::start_ws_server(
            ws_port,
            ws_rx,
            ws_auth.clone(),
            tls_config.clone(),
            host_str.clone(),
            ws_shutdown_rx.clone(),
        )
        .await
        {
            Ok(handle) => handle,
            Err(e) => {
                // Don't orphan llama-server when the dashboard fails to start
                let _ = child.kill().await;
                let _ = child.wait().await;
                return Err(e.context("Failed to start WebSocket dashboard server"));
            }
        };

        let protocol = if tls_config.is_some() {
            "https"
        } else {
            "http"
        };
        info!(
            "Dashboard enabled: {protocol}://{}:{}/dashboard",
            host_str, ws_port
        );

        // Start log parser task - parses all 7 metrics from log lines (same as TUI).
        let parser_handle = tokio::spawn(async move {
            let mut prev_line: Option<String> = None;
            while let Some(line) = stdout_rx.recv().await {
                let (metrics, _) = server_logs::parse_log_line(&line, prev_line.as_deref());
                prev_line = Some(line);
                let _ = log_metrics_tx.send(metrics).await;
            }
        });

        // Start metrics polling task
        let settings_clone = settings.clone();
        let model_name_clone = model.display_name.clone();
        let host_clone = settings.host.clone();
        let server_port_clone = settings.port;
        let pid_clone = server_pid;
        let cmd_display_clone = cmd_display.clone();
        let effective_ctx = if settings.rope_yarn_enabled && settings.rope_scale > 1.0 {
            (settings.context_length as f32 * settings.rope_scale) as u32
        } else {
            settings.context_length
        };
        let ws_shutdown_rx_clone = ws_shutdown_rx.clone();
        let log_metrics_rx_for_metrics = log_metrics_rx;
        let log_reader_clone = log_reader_handle;
        let parser_clone = parser_handle;
        tokio::spawn(async move {
            start_metrics_polling_task(
                effective_ctx,
                log_metrics_rx_for_metrics,
                host_clone,
                server_port_clone,
                pid_clone,
                model_name_clone,
                settings_clone,
                cmd_display_clone,
                tx,
                ws_shutdown_rx_clone,
            )
            .await;
            drop(log_reader_clone);
            drop(parser_clone);
        });

        Some(handle)
    } else {
        None
    };

    // Wait for either llama-server, API server, or Ctrl+C
    let mut api_error: Option<String> = None;
    let status = loop {
        select! {
            exit_result = child.wait() => {
                // llama-server exited — gracefully shut down API server and WS server
                let _ = ws_shutdown_tx.send(true);
                if let Some((_, _, tx)) = &mut api_server_handle {
                    let _ = tx.send(true);
                }
                break exit_result.unwrap_or_else(|e| {
                    tracing::error!("Failed to wait for llama-server: {}", e);
                    failed_exit_status()
                });
            }
            api_result = async {
                let (_, rx, _) = api_server_handle.as_mut().unwrap();
                rx.await
            }, if api_server_handle.is_some() => {
                match api_result {
                    Ok(Ok(())) => {
                        // API server shut down normally (llama-server exited first)
                    }
                    Ok(Err(e)) => {
                        // API server failed (e.g. bind error) — fail fast
                        error!("API proxy server failed: {e} — stopping llama-server");
                        api_error = Some(e);
                    }
                    Err(_) => {
                        error!("API proxy task failed unexpectedly — stopping llama-server");
                        api_error = Some("API proxy task failed unexpectedly".to_string());
                    }
                }
                if api_error.is_some() {
                    let _ = child.kill().await;
                }
                let _ = ws_shutdown_tx.send(true);
                if let Some((_, _, tx)) = &mut api_server_handle {
                    let _ = tx.send(true);
                }
                break child.wait().await.unwrap_or_else(|e| {
                    tracing::error!("Failed to wait for llama-server: {}", e);
                    failed_exit_status()
                });
            }
            _ = signal::ctrl_c() => {
                info!("Received SIGINT, shutting down llama-server...");
                let _ = child.kill().await;
                let _ = ws_shutdown_tx.send(true);
                if let Some((_, _, tx)) = &mut api_server_handle {
                    let _ = tx.send(true);
                }
            }
        }
    };

    // Drop the API server handle so the spawned task can finish
    if let Some((handle, _, _)) = api_server_handle {
        let _ = handle.await;
    }

    // Abort the WebSocket dashboard server
    if let Some(handle) = ws_server_handle {
        handle.abort();
    }

    // Fail fast if the API proxy never came up (e.g. port already in use)
    if let Some(e) = api_error {
        anyhow::bail!("API proxy server failed: {e}");
    }

    if status.success() {
        info!("llama-server exited normally");
    } else {
        info!("llama-server exited with status: {}", status);
    }

    if status.success() {
        Ok(())
    } else {
        anyhow::bail!("llama-server exited with status: {}", status)
    }
}

/// Create a cross-platform failed `ExitStatus` (exit code 1).
fn failed_exit_status() -> ExitStatus {
    #[cfg(windows)]
    {
        std::process::Command::new("cmd")
            .args(&["/c", "exit", "1"])
            .status()
            .expect("cmd not found")
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("sh")
            .arg("-c")
            .arg("exit 1")
            .status()
            .expect("sh not found")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_empty_input_selects_default() {
        assert_eq!(parse_picker_input("", 3), Some(1));
        assert_eq!(parse_picker_input("   ", 3), Some(1));
        assert_eq!(parse_picker_input("\n", 3), Some(1));
    }

    #[test]
    fn picker_valid_numbers() {
        assert_eq!(parse_picker_input("1", 3), Some(1));
        assert_eq!(parse_picker_input("2", 3), Some(2));
        assert_eq!(parse_picker_input("3", 3), Some(3));
        assert_eq!(parse_picker_input(" 2\n", 3), Some(2));
        assert_eq!(parse_picker_input("01", 3), Some(1));
    }

    #[test]
    fn picker_rejects_invalid() {
        assert_eq!(parse_picker_input("0", 3), None);
        assert_eq!(parse_picker_input("4", 3), None);
        assert_eq!(parse_picker_input("999", 3), None);
        assert_eq!(parse_picker_input("abc", 3), None);
        assert_eq!(parse_picker_input("-1", 3), None);
        assert_eq!(parse_picker_input("1.5", 3), None);
    }
}
