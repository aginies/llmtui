use std::collections::VecDeque;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use axum::Json;
use axum::Router;
use axum::body::{Body, Bytes, to_bytes};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use futures_util::StreamExt;
use tower_http::trace::TraceLayer;
use tracing::info;

use crate::models::clean_host;

use reqwest::Client;

use crate::backend::memory::{self, AnswerCapture};
use crate::backend::web_context;
use crate::backend::web_search;

/// HTTP hop-by-hop headers to strip when proxying.
const HOP_BY_HOP: &[&str] = &[
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "host",
    "content-length",
];

/// Whether a request header should be forwarded to llama-server.
/// Drops hop-by-hop headers, the client credential, and `x-web-search`
/// (a client instruction consumed by the proxy, not a llama-server header).
fn is_forwarded_header(name: &str) -> bool {
    !HOP_BY_HOP.contains(&name)
        && name != "authorization"
        && name != "x-web-search"
}

pub struct StatusCache {
    pub models: usize,
    pub cached_at: Instant,
    pub metrics: Option<crate::models::ServerMetrics>,
    pub metrics_at: Instant,
    pub log_metrics: crate::backend::server_logs::ServerLogMetrics,
    pub log_metrics_at: Instant,
    /// Last raw log line, kept for cross-line parsing (e.g. tokens-per-second).
    pub log_prev_line: Option<String>,
}

pub struct WebSearchConfig {
    pub engine: String,
    pub engine_url: String,
    pub enabled: bool,
    pub api_key: Option<String>,
    /// Cross-session memory (question/answer records injected into prompts).
    pub memory_enabled: bool,
}

/// Live generation-speed tracker for streamed completions.
///
/// Counts token deltas arriving over the SSE stream and computes tokens/s
/// over a moving window. Same approach as pi-llama-chooser's speed.ts:
/// each token gets a timestamp, and the rate is the number of tokens within
/// the window divided by the window span. This gives a live per-token t/s
/// without relying on llama-server's throttled log output or /metrics
/// gauges (which only flush generation stats at request end).
#[derive(Debug, Default)]
pub struct StreamSpeedTracker {
    /// (arrival time, cumulative token count) samples, oldest first.
    samples: VecDeque<(Instant, u64)>,
    token_count: u64,
    last_rate: Option<f64>,
}

impl StreamSpeedTracker {
    /// Moving window for the rate computation.
    const WINDOW: Duration = Duration::from_millis(1500);
    /// Minimum span before a rate is trusted (avoids startup spikes).
    const MIN_SPAN: Duration = Duration::from_millis(300);
    /// Considered "generating" if a token arrived within this time.
    const ACTIVE: Duration = Duration::from_secs(3);

    /// Record one streamed token.
    pub fn on_token(&mut self) {
        self.token_count += 1;
        self.samples.push_back((Instant::now(), self.token_count));
    }

    /// Live tokens/s over the moving window, if enough data has arrived.
    pub fn rate(&mut self) -> Option<f64> {
        let now = Instant::now();
        while self.samples.len() > 1 && now.duration_since(self.samples[0].0) > Self::WINDOW {
            self.samples.pop_front();
        }
        // Hard cap to prevent unbounded growth during very long generations.
        if self.samples.len() > 1000 {
            let keep = self.samples.len() - 500;
            for _ in 0..keep {
                self.samples.pop_front();
            }
        }
        let oldest = self.samples.front()?;
        let span = now.duration_since(oldest.0);
        if span < Self::MIN_SPAN {
            return self.last_rate;
        }
        let tokens = self.token_count - oldest.1;
        if tokens == 0 {
            return self.last_rate;
        }
        let rate = tokens as f64 / span.as_secs_f64();
        self.last_rate = Some(rate);
        Some(rate)
    }

    /// True if a token arrived recently (generation in progress).
    pub fn is_active(&self) -> bool {
        self.samples
            .back()
            .is_some_and(|(ts, _)| Instant::now().duration_since(*ts) < Self::ACTIVE)
    }

    /// Clear all state (new request).
    pub fn reset(&mut self) {
        self.samples.clear();
        self.token_count = 0;
        self.last_rate = None;
    }
}

/// True if an SSE line is a token delta (non-empty `content` or `reasoning`).
/// Role-only and finish-only deltas, as well as `data: [DONE]`, don't count.
fn is_token_delta_line(line: &str) -> bool {
    let payload = match line.strip_prefix("data:") {
        Some(p) => p.trim_start(),
        None => return false,
    };
    if payload == "[DONE]" {
        return false;
    }
    has_nonempty_field(payload, "content") || has_nonempty_field(payload, "reasoning")
}

/// True if the JSON payload has `"field":"<non-empty string>"`.
fn has_nonempty_field(json: &str, field: &str) -> bool {
    let needle = format!("\"{}\":", field);
    let Some(idx) = json.find(&needle) else {
        return false;
    };
    let rest = json[idx + needle.len()..].trim_start();
    // Non-empty string: the char right after the opening quote is not the
    // closing quote. (Escaped quotes like "\"" are non-empty and pass.)
    rest.starts_with('"') && rest.len() >= 2 && rest.as_bytes().get(1) != Some(&b'"')
}

/// Feed raw SSE bytes into a line buffer, count token deltas, and feed the
/// cross-session memory capture (if any).
///
/// SSE lines can be split across TCP chunks, so complete lines are
/// reassembled from the buffer before counting.
fn count_stream_tokens(
    line_buf: &mut Vec<u8>,
    chunk: &Bytes,
    tracker: &Arc<Mutex<StreamSpeedTracker>>,
    capture: &mut Option<AnswerCapture>,
) {
    line_buf.extend_from_slice(chunk);
    let mut tokens = 0usize;
    while let Some(pos) = line_buf.iter().position(|&b| b == b'\n') {
        let line: Vec<u8> = line_buf.drain(..=pos).collect();
        let line_str = String::from_utf8_lossy(&line);
        if is_token_delta_line(&line_str) {
            tokens += 1;
        }
        // Memory capture: accumulate answer deltas; the record is written
        // (once) when the stream completes, then the capture is dropped.
        if let Some(cap) = capture.as_mut() {
            cap.feed_sse_line(&line_str);
            if cap.is_done() {
                *capture = None;
            }
        }
    }
    // Safety cap: a malformed stream without newlines must not grow unbounded.
    if line_buf.len() > 64 * 1024 {
        line_buf.clear();
    }
    if tokens > 0 {
        let mut t = tracker.lock().unwrap_or_else(|e| e.into_inner());
        for _ in 0..tokens {
            t.on_token();
        }
    }
}

type LogCallback = Arc<Mutex<Option<Box<dyn Fn(String) + Send + Sync>>>>;

#[derive(Clone)]
pub struct ApiState {
    pub server_url: String,
    pub server_host: String,
    pub server_port: u16,
    pub api_key: Option<String>,
    pub model_name: String,
    pub pid: u32,
    pub start_time: Instant,
    pub port: u16,
    pub client: reqwest::Client,
    pub status_cache: Arc<RwLock<StatusCache>>,
    pub log_rx: Option<Arc<Mutex<tokio::sync::mpsc::Receiver<String>>>>,
    pub system_prompt_preset_name: String,
    pub web_search_config: Arc<RwLock<WebSearchConfig>>,
    pub log_callback: LogCallback,
    /// WebSocket dashboard port (0 = disabled). Exposed via /api/status so
    /// the web chat can connect to the WS metrics channel for full stats.
    pub ws_port: u16,
    /// WebSocket dashboard auth key (None = no auth).
    pub ws_auth: Option<String>,
    /// Effective context length (context_length * rope_scale), 0 = use raw ctx_max.
    pub effective_ctx: u32,
    /// Root directory for received file transfers (see `serve_transfer`).
    pub transfer_dir: PathBuf,
    /// Live generation-speed tracker for streamed completions (shared with
    /// the TUI for live t/s display).
    pub speed_tracker: Arc<Mutex<StreamSpeedTracker>>,
}

fn extract_api_key(headers: &axum::http::HeaderMap) -> Option<String> {
    headers
        .get("Authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|s| s.to_string())
}

async fn auth_middleware(
    State(state): State<ApiState>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    tracing::debug!("auth_middleware: api_key={:?}", state.api_key.is_some());
    if let Some(expected) = &state.api_key {
        let provided = extract_api_key(req.headers());
        let expected_bytes = expected.as_bytes();
        let not_equal = if let Some(provided_str) = provided {
            constant_time_not_eq(provided_str.as_bytes(), expected_bytes)
        } else {
            true
        };
        if not_equal {
            tracing::debug!(
                "auth_middleware: rejecting request, not_equal={}",
                not_equal
            );
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({"error": "Unauthorized"})),
            )
                .into_response();
        }
    }
    next.run(req).await
}

/// Constant-time byte comparison: returns true if a != b.
/// Always processes all bytes regardless of where the first difference occurs.
fn constant_time_not_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return true;
    }
    let mut result: u8 = 0;
    for (x, y) in a.iter().zip(b.iter()) {
        result |= x ^ y;
    }
    result != 0
}

/// Proxy a request to the llama-server backend with SSE streaming support.
/// Checks Content-Type: if text/event-stream, streams the body; otherwise buffers.
/// Timeout for the model-driven search evaluation pass (pass 1 of 2). Local
/// models can be slow on long conversations, so this is generous; on expiry
/// the request is forwarded untouched (never with a literal confirmation as
/// the search query).
const WEB_EVAL_TIMEOUT: Duration = Duration::from_secs(60);

/// Generation cap for the evaluation pass — the expected reply is a single
/// marker line; the headroom covers reasoning models that think first.
const WEB_EVAL_MAX_TOKENS: u32 = 512;

/// Push a message to the TUI log (best-effort; survives a poisoned lock).
fn api_log(state: &ApiState, msg: impl Into<String>) {
    let cb = state.log_callback.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(c) = cb.as_ref() {
        c(msg.into());
    }
}

/// Whether the model-driven search evaluation pass should run for this
/// request: the toggle is on (`X-Web-Search: always`), web search is enabled
/// server-side, the message has usable non-empty text, and it carries no
/// explicit `$web`/`$furl` token (those are literal user intent and keep the
/// existing behavior).
fn eval_gate_applies(ws_enabled: bool, force_web: bool, content: Option<&str>) -> bool {
    ws_enabled
        && force_web
        && content.is_some_and(|c| {
            !c.trim().is_empty()
                && !web_search::needs_search(c)
                && web_search::extract_fetch_urls(c).is_empty()
        })
}

/// Pass 1 of the model-driven search evaluation: ask the model — with the
/// full conversation in context — whether the user's latest message needs a
/// web search, and if so let it formulate the query itself. This resolves
/// confirmations like "yes, do it" against the assistant's previous proposal
/// instead of sending the bare confirmation to the search engine.
///
/// Returns `Some(query)` when the model requested a search, `None` for
/// `[NO_SEARCH]`, unparseable output, or any failure (the request is then
/// forwarded untouched).
async fn evaluate_search_need(
    state: &ApiState,
    request_json: &serde_json::Value,
) -> Option<String> {
    let eval_body = web_context::build_eval_request(request_json, WEB_EVAL_MAX_TOKENS);
    let url = format!("{}/v1/chat/completions", state.server_url);

    let response = match tokio::time::timeout(
        WEB_EVAL_TIMEOUT,
        state.client.post(&url).json(&eval_body).send(),
    )
    .await
    {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => {
            info!("Web search evaluation: request failed: {}", e);
            api_log(state, format!("Web search evaluation failed: {}", e));
            return None;
        }
        Err(_) => {
            info!(
                "Web search evaluation timed out after {}s",
                WEB_EVAL_TIMEOUT.as_secs()
            );
            api_log(state, "Web search evaluation timed out".to_string());
            return None;
        }
    };

    if !response.status().is_success() {
        let status = response.status();
        info!("Web search evaluation: llama-server returned {}", status);
        api_log(
            state,
            format!("Web search evaluation: server returned {}", status),
        );
        return None;
    }

    let body: serde_json::Value = match response.json().await {
        Ok(b) => b,
        Err(e) => {
            info!("Web search evaluation: response parse failed: {}", e);
            api_log(
                state,
                format!("Web search evaluation: response parse failed: {}", e),
            );
            return None;
        }
    };

    let content = body
        .get("choices")
        .and_then(|c| c.as_array())
        .and_then(|a| a.first())
        .and_then(|c| c.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(|c| c.as_str())
        .unwrap_or("");

    match web_context::parse_eval_response(content) {
        Some(query) => {
            info!("Web search evaluation: model requested search for '{}'", query);
            api_log(
                state,
                format!("Web search evaluation: search requested — query: '{}'", query),
            );
            Some(query)
        }
        None => {
            let preview: String = content.chars().take(120).collect();
            info!("Web search evaluation: no search (model output: '{}')", preview);
            api_log(
                state,
                format!("Web search evaluation: no search needed (output: '{}')", preview),
            );
            None
        }
    }
}

async fn proxy_streaming(
    State(state): State<ApiState>,
    req: axum::extract::Request,
) -> impl IntoResponse {
    let path = req.uri().path().to_string();
    let method = req.method().clone();
    let headers = req.headers().clone();

    let url = format!("{}{}", state.server_url, path);

    // For chat completions and completions, drain body and optionally inject web search
    if (path == "/v1/chat/completions" || path == "/v1/completions")
        && method == axum::http::Method::POST
    {
        info!("API: proxying {} {}", method, path);
        {
            let cb = state.log_callback.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(c) = cb.as_ref() {
                c(format!("API: proxying {} {}", method, path));
            }
        }
        // Reset the live speed tracker for a new request (unless a previous
        // stream is still active — concurrent requests share the tracker).
        {
            let mut t = state
                .speed_tracker
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if !t.is_active() {
                t.reset();
            }
        }
        let body_bytes = match to_bytes(req.into_body(), 10 * 1024 * 1024).await {
            Ok(b) => b,
            Err(e) => {
                info!("Failed to collect request body for {}: {}", path, e);
                return (
                    StatusCode::BAD_GATEWAY,
                    Json(
                        serde_json::json!({"error": format!("Failed to read request body: {}", e)}),
                    ),
                )
                    .into_response();
            }
        };

        let body_bytes = body_bytes;
        let mut request_json: serde_json::Value = match serde_json::from_slice(&body_bytes) {
            Ok(j) => j,
            Err(e) => {
                info!("Failed to parse request JSON for {}: {}", path, e);
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({"error": format!("Invalid JSON: {}", e)})),
                )
                    .into_response();
            }
        };

        let (ws_enabled, ws_engine, ws_engine_url, ws_api_key, ws_memory) = {
            let ws_cfg = state
                .web_search_config
                .read()
                .unwrap_or_else(|e| e.into_inner());
            (
                ws_cfg.enabled,
                ws_cfg.engine.clone(),
                ws_cfg.engine_url.clone(),
                ws_cfg.api_key.clone().unwrap_or_default(),
                ws_cfg.memory_enabled,
            )
        };
        // Client-requested forced search (the chat "search with every message"
        // toggle). Still gated by ws_enabled inside build_injected_prompt.
        let force_web = headers
            .get("x-web-search")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.eq_ignore_ascii_case("always"));
        let enabled_msg = format!(
            "API: web_search_enabled={}, preset='{}', engine='{}'",
            ws_enabled, state.system_prompt_preset_name, ws_engine
        );
        info!("{}", enabled_msg);
        api_log(&state, enabled_msg);

        // Model-driven evaluation (toggle "search with every message"): the
        // model itself decides whether the message needs a web search and
        // formulates the query from the conversation context — so confirmations
        // like "yes, do it" resolve against the assistant's previous proposal
        // instead of hitting the engine literally. Explicit `$web`/`$furl`
        // tokens bypass the evaluation: they are literal user intent.
        let last_content = web_context::extract_last_message_content(&request_json);
        let eval_ran = eval_gate_applies(ws_enabled, force_web, last_content.as_deref());
        let eval_query = if eval_ran {
            evaluate_search_need(&state, &request_json).await
        } else {
            None
        };

        let result = if eval_ran && eval_query.is_none() {
            // The model evaluated the message and needs no fresh web info (or
            // the evaluation failed) — forward the request untouched instead of
            // searching the literal message text.
            web_context::InjectedPrompt {
                content: String::new(),
                performed: false,
                sources: Vec::new(),
            }
        } else {
            web_context::build_injected_prompt(
                &state.system_prompt_preset_name,
                &request_json,
                ws_enabled,
                &ws_engine,
                &ws_engine_url,
                &ws_api_key,
                force_web,
                eval_query.as_deref(),
                &state.log_callback,
            )
            .await
        };

        let performed_msg = format!(
            "API: web search performed={}, content_len={}",
            result.performed,
            result.content.len()
        );
        info!("{}", performed_msg);
        api_log(&state, performed_msg);
        // Index of the last *user* message — the one web/memory context is
        // injected into. Clients may append assistant messages after the
        // user's turn, so `messages.last()` is not always the right target
        // (mirrors extract_last_message_content's backwards scan).
        let last_user_idx = request_json
            .get("messages")
            .and_then(|m| m.as_array())
            .and_then(|arr| {
                arr.iter().rposition(|m| {
                    m.get("role").and_then(|r| r.as_str()) == Some("user")
                })
            });

        // Remember the original question for the memory record, before any
        // injection rewrites the content. When the evaluation pass formulated
        // a query, prefer it: "booking florence hotels" beats "yes, do it".
        let memory_question = if ws_memory {
            eval_query.or_else(|| web_context::extract_last_message_content(&request_json))
        } else {
            None
        };

        if result.performed
            && !result.content.is_empty()
            && let Some(obj) = request_json.as_object_mut()
            && let Some(messages) = obj.get_mut("messages").and_then(|m| m.as_array_mut())
            && let Some(idx) = last_user_idx
            && let Some(last) = messages.get_mut(idx)
            && let Some(content_val) = last.get_mut("content")
        {
            *content_val = serde_json::Value::String(result.content);
        }

        // Cross-session memory: inject similar past exchanges (if any), then
        // set up the answer capture for this completion.
        let memory_capture = if ws_memory {
            if let Some(question) = memory_question.as_deref()
                && let Some(block) =
                    memory::build_memory_block(question, &request_json, memory::global_store())
                && let Some(obj) = request_json.as_object_mut()
                && let Some(messages) = obj.get_mut("messages").and_then(|m| m.as_array_mut())
                && let Some(idx) = last_user_idx
                && let Some(last) = messages.get_mut(idx)
                && let Some(content_val) = last.get_mut("content")
            {
                match content_val {
                    serde_json::Value::String(s) => {
                        *content_val = serde_json::Value::String(format!("{}{}", block, s));
                    }
                    serde_json::Value::Array(parts) => {
                        parts.insert(0, serde_json::json!({"type": "text", "text": block}));
                    }
                    _ => {}
                }
            }
            Some(AnswerCapture::new(
                memory::global_store().clone(),
                memory_question.unwrap_or_default(),
                result.sources.clone(),
                result.performed,
            ))
        } else {
            None
        };

        let modified_body = request_json.clone();

        if let Some(messages) = modified_body.get("messages").and_then(|m| m.as_array()) {
            let last_content = messages
                .last()
                .and_then(|m| m.get("content").and_then(|c| c.as_str()))
                .unwrap_or("");
            info!(
                "Prompt to llama-server: {} messages, last content ({} chars):\n{}",
                messages.len(),
                last_content.len(),
                last_content
            );
        }

        let body_stream = futures_util::stream::once(async move {
            Ok::<Bytes, std::convert::Infallible>(Bytes::from(
                serde_json::to_vec(&modified_body).unwrap_or(body_bytes.to_vec()),
            ))
        });

        let mut request_builder = state.client.post(&url);

        let mut filtered = axum::http::HeaderMap::new();
        for (name, value) in headers.iter() {
            if is_forwarded_header(name.as_str()) {
                filtered.insert(name, value.clone());
            }
        }
        request_builder = request_builder.headers(filtered);

        let response = request_builder
            .body(reqwest::Body::wrap_stream(body_stream))
            .send()
            .await;

        let response =
            handle_response(response, &path, state.speed_tracker.clone(), memory_capture).await;
        return response.into_response();
    }

    // Stream request body directly to backend (no drain to memory)
    let body_stream = req
        .into_body()
        .into_data_stream()
        .map(|r| r.map_err(|e| std::io::Error::other(format!("{}", e))));

    let mut request_builder = match method {
        axum::http::Method::GET => state.client.get(&url),
        axum::http::Method::POST => state.client.post(&url),
        axum::http::Method::PUT => state.client.put(&url),
        axum::http::Method::DELETE => state.client.delete(&url),
        _ => {
            return (
                StatusCode::METHOD_NOT_ALLOWED,
                Json(serde_json::json!({"error": "Method not supported"})),
            )
                .into_response();
        }
    };

    let mut filtered = axum::http::HeaderMap::new();
    for (name, value) in headers.iter() {
        if is_forwarded_header(name.as_str()) {
            filtered.insert(name, value.clone());
        }
    }
    request_builder = request_builder.headers(filtered);

    let response = request_builder
        .body(reqwest::Body::wrap_stream(body_stream))
        .send()
        .await;

    let response = handle_response(response, &path, state.speed_tracker.clone(), None).await;
    response.into_response()
}

async fn handle_response(
    response: Result<reqwest::Response, reqwest::Error>,
    path: &str,
    speed_tracker: Arc<Mutex<StreamSpeedTracker>>,
    mut memory_capture: Option<AnswerCapture>,
) -> impl IntoResponse {
    match response {
        Ok(resp) => {
            let status = resp.status();
            let headers = resp.headers().clone();
            let is_sse = resp
                .headers()
                .get(axum::http::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(|v| v.contains("text/event-stream"))
                .unwrap_or(false);

            if is_sse {
                // Count streamed token deltas for chat/completions to feed the
                // live generation-speed tracker (TUI + /api/status).
                let tracker = if path == "/v1/chat/completions" || path == "/v1/completions" {
                    Some(speed_tracker)
                } else {
                    None
                };
                let mut line_buf: Vec<u8> = Vec::new();
                let stream = resp.bytes_stream().map(move |result| {
                    if let (Some(tracker), Ok(bytes)) = (&tracker, &result) {
                        count_stream_tokens(&mut line_buf, bytes, tracker, &mut memory_capture);
                    }
                    result.map_err(std::io::Error::other)
                });
                let mut response = axum::response::Response::new(Body::from_stream(stream));
                *response.status_mut() = status;
                for (name, value) in headers.iter() {
                    response.headers_mut().insert(name, value.clone());
                }
                response
            } else {
                let bytes = match resp.bytes().await {
                    Ok(b) => b,
                    Err(e) => {
                        info!("Failed to read response body for {}: {}", path, e);
                        return (
                            StatusCode::BAD_GATEWAY,
                            Json(serde_json::json!({"error": format!("Failed to read backend response: {}", e)})),
                        )
                            .into_response();
                    }
                };
                // Non-streaming response: capture the answer for memory.
                if let Some(mut cap) = memory_capture {
                    cap.feed_json_body(&bytes);
                }
                (status, headers, bytes).into_response()
            }
        }
        Err(e) => {
            info!("Proxy error for {}: {}", path, e);
            (
                StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({"error": format!("Backend unavailable: {}", e)})),
            )
                .into_response()
        }
    }
}

/// Simple health check endpoint - no auth, verifies backend
async fn security_headers(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> impl IntoResponse {
    let mut resp = next.run(req).await;
    resp.headers_mut()
        .entry(axum::http::header::X_CONTENT_TYPE_OPTIONS)
        .or_insert("nosniff".parse().unwrap());
    resp.headers_mut()
        .entry(axum::http::header::X_FRAME_OPTIONS)
        .or_insert("DENY".parse().unwrap());
    resp.headers_mut()
        .entry(axum::http::header::CONTENT_SECURITY_POLICY)
        .or_insert("default-src 'self' blob:; script-src 'self' 'unsafe-inline' https://cdn.jsdelivr.net https://cdnjs.cloudflare.com; style-src 'self' 'unsafe-inline' https://cdnjs.cloudflare.com; img-src 'self' data:; connect-src 'self' ws: wss:".parse().unwrap());
    resp
}

/// Dynamic CORS middleware: validates Origin header against allowed hosts.
/// Allows localhost, 127.0.0.1, and the configured bind host.
async fn cors_middleware(
    State(allowed_origins): State<Arc<Vec<String>>>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> impl IntoResponse {
    let origin = req
        .headers()
        .get(axum::http::header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    let allowed = origin
        .as_ref()
        .map(|o| {
            let origin_host = o
                .strip_prefix("http://")
                .or_else(|| o.strip_prefix("https://"))
                .and_then(|u| u.split('/').next())
                .map(|h| h.strip_suffix(':').unwrap_or(h))
                .unwrap_or("");
            allowed_origins.iter().any(|a| a == origin_host)
        })
        .unwrap_or(false);

    if req.method() == axum::http::Method::OPTIONS {
        if allowed {
            let mut resp = axum::response::Response::new(Body::empty());
            if let Some(origin) = origin
                && let Ok(origin_header) = origin.parse()
            {
                resp.headers_mut().insert(
                    axum::http::header::ACCESS_CONTROL_ALLOW_ORIGIN,
                    origin_header,
                );
            }
            resp.headers_mut().insert(
                axum::http::header::ACCESS_CONTROL_ALLOW_METHODS,
                "GET, POST, PUT, DELETE, OPTIONS".parse().unwrap(),
            );
            resp.headers_mut().insert(
                axum::http::header::ACCESS_CONTROL_ALLOW_HEADERS,
                "Content-Type, Authorization".parse().unwrap(),
            );
            resp
        } else {
            StatusCode::METHOD_NOT_ALLOWED.into_response()
        }
    } else {
        let mut resp = next.run(req).await;
        if allowed && let Some(o) = origin {
            if let Ok(origin_header) = o.parse() {
                resp.headers_mut().insert(
                    axum::http::header::ACCESS_CONTROL_ALLOW_ORIGIN,
                    origin_header,
                );
            }
            resp.headers_mut().insert(
                axum::http::header::ACCESS_CONTROL_ALLOW_HEADERS,
                "Content-Type, Authorization".parse().unwrap(),
            );
        }
        resp
    }
}

/// Simple health check endpoint - no auth, verifies backend
async fn health(State(state): State<ApiState>) -> impl IntoResponse {
    let resp = state
        .client
        .get(format!("{}/health", state.server_url))
        .send()
        .await;

    match resp {
        Ok(response) if response.status().is_success() => Json(serde_json::json!({
            "status": "ok",
            "backend": "healthy"
        })),
        Ok(_) => Json(serde_json::json!({
            "status": "degraded",
            "backend": "unreachable"
        })),
        Err(_) => Json(serde_json::json!({
            "status": "degraded",
            "backend": "unreachable"
        })),
    }
}

/// Custom status endpoint.
const STATUS_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(5);

#[axum::debug_handler]
async fn status(State(state): State<ApiState>) -> impl IntoResponse {
    let uptime = state.start_time.elapsed();
    let uptime_secs = uptime.as_secs();

    let loaded_models = {
        let (is_stale, cached_models) = {
            let cache = state.status_cache.read().unwrap_or_else(|e| e.into_inner());
            (cache.cached_at.elapsed() >= STATUS_CACHE_TTL, cache.models)
        };
        if !is_stale {
            cached_models
        } else {
            match state
                .client
                .get(format!("{}/models", state.server_url))
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => {
                    let val: Option<serde_json::Value> = resp.json().await.ok();
                    let data = val
                        .as_ref()
                        .and_then(|v| v.get("data"))
                        .and_then(|d| d.as_array());
                    let c = data.map(|a| a.len()).unwrap_or(0);
                    let mut cache = state
                        .status_cache
                        .write()
                        .unwrap_or_else(|e| e.into_inner());
                    cache.models = c;
                    cache.cached_at = Instant::now();
                    c
                }
                _ => {
                    let mut cache = state
                        .status_cache
                        .write()
                        .unwrap_or_else(|e| e.into_inner());
                    cache.models = 0;
                    cache.cached_at = Instant::now();
                    0
                }
            }
        }
    };

    let metrics = {
        let stale = state
            .status_cache
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .metrics_at
            .elapsed()
            >= STATUS_CACHE_TTL;
        if state.server_port == 0 {
            // No backend server port yet — nothing to fetch.
            None
        } else if !stale {
            state
                .status_cache
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .metrics
                .clone()
        } else {
            let m = crate::backend::server::get_metrics(
                &state.server_host,
                state.server_port,
                Some(&state.model_name),
                Some(state.pid),
            )
            .await
            .ok();
            let mut cache = state
                .status_cache
                .write()
                .unwrap_or_else(|e| e.into_inner());
            cache.metrics = m.clone();
            cache.metrics_at = Instant::now();
            m
        }
    };

    // Drain llama-server log lines (if wired) and parse metrics from them.
    // Log-parsed ctx_used/decoded_tokens/gen_tps are the source of truth when
    // the /metrics API returns 0 (same strategy as TUI tick_metrics).
    // Values expire after STATUS_CACHE_TTL so a stopped server doesn't show stale ctx.
    let mut log_metrics = crate::backend::server_logs::ServerLogMetrics::default();
    let log_stale = state
        .status_cache
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .log_metrics_at
        .elapsed()
        >= STATUS_CACHE_TTL;
    if let Some(rx_arc) = &state.log_rx {
        // Seed prev_line from cache so cross-line patterns (e.g. tokens-per-second)
        // keep working across polls, like the TUI tick_server_logs does.
        let mut prev_line = state
            .status_cache
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .log_prev_line
            .clone();
        let mut any = false;
        let mut rx = rx_arc.lock().unwrap_or_else(|e| e.into_inner());
        while let Ok(line) = rx.try_recv() {
            let (m, _is_gen) =
                crate::backend::server_logs::parse_log_line(&line, prev_line.as_deref());
            // Merge field-by-field so a line with only ctx_used doesn't clobber gen_tps.
            if m.ctx_used.is_some() {
                log_metrics.ctx_used = m.ctx_used;
                any = true;
            }
            if m.decoded_tokens.is_some() {
                log_metrics.decoded_tokens = m.decoded_tokens;
                any = true;
            }
            if m.gen_tps.is_some() {
                log_metrics.gen_tps = m.gen_tps;
                any = true;
            }
            prev_line = Some(line);
        }
        // Always persist prev_line (even when no line parsed) so cross-line
        // patterns (e.g. tokens-per-second) keep working across polls.
        {
            let mut cache = state
                .status_cache
                .write()
                .unwrap_or_else(|e| e.into_inner());
            if any {
                cache.log_metrics = log_metrics.clone();
                cache.log_metrics_at = Instant::now();
            }
            cache.log_prev_line = prev_line;
        }
        if !any && !log_stale {
            log_metrics = state
                .status_cache
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .log_metrics
                .clone();
        }
    } else if !log_stale {
        log_metrics = state
            .status_cache
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .log_metrics
            .clone();
    }

    // Live context occupancy. `/metrics` exposes no KV-cache gauge on current
    // llama-server builds (and its `n_tokens_max` is a high-watermark counter,
    // not the window), so `/slots` is the authoritative source: it reports the
    // real per-slot `n_ctx` and how many tokens the slot currently holds.
    // Log-parsed values are only a fallback for `--no-slots` servers.
    let slot_ctx = if state.server_port == 0 {
        None
    } else {
        crate::backend::server::get_slot_context(&state.server_host, state.server_port)
            .await
            .ok()
    };

    let metrics_json = metrics.as_ref().map(|m| {
        let ctx_used = log_metrics.ctx_used.unwrap_or(m.ctx_used);
        let decoded_tokens = log_metrics.decoded_tokens.unwrap_or(m.decoded_tokens);
        // Live stream-counted t/s (per-token) beats log parsing (throttled
        // by llama.cpp: 100-token threshold, 3 s period).
        let stream_tps = {
            let mut t = state.speed_tracker.lock().unwrap_or_else(|e| e.into_inner());
            if t.is_active() {
                t.rate()
            } else {
                None
            }
        };
        let gen_tps = stream_tps.or(log_metrics.gen_tps).unwrap_or(m.gen_tps);
        // Priority: live /slots > context length the proxy was started with
        // (a snapshot, stale after a model switch in router mode) > /metrics.
        let (ctx_used, ctx_max) = match slot_ctx {
            Some(s) => (s.used, s.max),
            None if state.effective_ctx > 0 => (ctx_used, state.effective_ctx),
            None => (ctx_used, m.ctx_max),
        };
        serde_json::json!({
            "tps": m.tps,
            "prompt_tps": m.prompt_tps,
            "gen_tps": gen_tps,
            "latency_ms": if gen_tps > 0.0 { 1000.0 / gen_tps } else if m.tps > 0.0 { 1000.0 / m.tps } else { 0.0 },
            "latency_per_token_ms": if gen_tps > 0.0 { 1000.0 / gen_tps } else if m.tps > 0.0 { 1000.0 / m.tps } else { 0.0 },
            "ctx_used": ctx_used,
            "ctx_max": ctx_max,
            "gpu_mem_used": m.gpu_mem_used,
            "gpu_mem_total": m.gpu_mem_total,
            "ram_used": m.ram_used,
            "cpu_usage": m.cpu_usage,
            "decoded_tokens": decoded_tokens,
            "prompt_progress": 0.0,
            "prompt_tps_eval": 0.0,
            "busy": m.busy,
        })
    });

    let web_search_status = {
        let ws = state
            .web_search_config
            .read()
            .unwrap_or_else(|e| e.into_inner());
        serde_json::json!({
            "enabled": ws.enabled,
            "engine": ws.engine,
            "memory_enabled": ws.memory_enabled,
        })
    };

    Json(serde_json::json!({
        "status": "running",
        "pid": state.pid,
        "port": state.port,
        "model": state.model_name,
        "uptime_seconds": uptime_secs,
        "loaded_models": loaded_models,
        "metrics": metrics_json,
        "ws_port": state.ws_port,
        "ws_auth": state.ws_auth,
        "web_search": web_search_status,
    }))
}

/// Serve the chat HTML page.
async fn chat_handler() -> impl IntoResponse {
    (
        [(axum::http::header::CACHE_CONTROL, "no-store")],
        axum::response::Html(include_str!("chat.html").to_string()),
    )
}

/// POST /api/travel/render — turn travel-mode trip JSON into a standalone
/// HTML page, offered as a download. Validation errors → 400.
async fn travel_render(Json(trip): Json<crate::backend::travel::TripData>) -> impl IntoResponse {
    let mut trip = trip;
    if let Err(e) = trip.validate() {
        return (
            StatusCode::BAD_REQUEST,
            format!("invalid trip data: {e}"),
        )
            .into_response();
    }
    match crate::backend::travel::render_trip_html(&trip) {
        Ok(html) => {
            let filename =
                format!("trip-{}.html", crate::backend::travel::trip_slug(&trip.title));
            let disposition = format!("attachment; filename=\"{filename}\"");
            (
                [
                    (
                        axum::http::header::CONTENT_TYPE,
                        "text/html; charset=utf-8",
                    ),
                    (axum::http::header::CONTENT_DISPOSITION, &disposition),
                ],
                html,
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("page render failed: {e}"),
        )
            .into_response(),
    }
}

/// Web app manifest: the chat page can be installed as a standalone app.
const WEB_MANIFEST: &str = r##"{
  "name": "llm-manager Chat",
  "short_name": "llm-chat",
  "description": "Chat with the locally loaded llama.cpp model",
  "start_url": "/chat",
  "scope": "/",
  "display": "standalone",
  "background_color": "#1a1b26",
  "theme_color": "#1a1b26",
  "icons": [
    { "src": "/icon.svg", "sizes": "any", "type": "image/svg+xml", "purpose": "any" },
    { "src": "/icon.svg", "sizes": "any", "type": "image/svg+xml", "purpose": "maskable" }
  ]
}
"##;

/// App icon, inline SVG (no binary asset to ship).
const APP_ICON: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 192 192" width="192" height="192" role="img" aria-label="llm-manager">
  <rect width="192" height="192" rx="40" fill="#1a1b26"/>
  <path d="M52 52h88a18 18 0 0 1 18 18v52a18 18 0 0 1-18 18h-44l-30 22v-22h-14a18 18 0 0 1-18-18V70a18 18 0 0 1 18-18z" fill="#7aa2f7"/>
  <circle cx="74" cy="96" r="9" fill="#1a1b26"/>
  <circle cx="96" cy="96" r="9" fill="#1a1b26"/>
  <circle cx="118" cy="96" r="9" fill="#1a1b26"/>
</svg>
"##;

async fn manifest_handler() -> impl IntoResponse {
    (
        [
            (axum::http::header::CONTENT_TYPE, "application/manifest+json"),
            (axum::http::header::CACHE_CONTROL, "no-store"),
        ],
        WEB_MANIFEST,
    )
}

async fn icon_handler() -> impl IntoResponse {
    (
        [
            (axum::http::header::CONTENT_TYPE, "image/svg+xml"),
            (axum::http::header::CACHE_CONTROL, "max-age=86400"),
        ],
        APP_ICON,
    )
}

/// Bundled configuration for starting the API proxy server.
pub struct StartApiOptions {
    pub addr: SocketAddr,
    pub api_key: Option<String>,
    pub server_port: u16,
    pub model_name: String,
    pub pid: u32,
    pub shutdown_rx: tokio::sync::watch::Receiver<bool>,
    pub host: String,
    pub tls_config: Option<axum_server::tls_rustls::RustlsConfig>,
    pub system_prompt_preset_name: String,
    pub web_search_config: Arc<RwLock<WebSearchConfig>>,
    pub log_callback: LogCallback,
    pub log_rx: Option<Arc<Mutex<tokio::sync::mpsc::Receiver<String>>>>,
    pub ws_port: u16,
    pub ws_auth: Option<String>,
    pub effective_ctx: u32,
    pub chat_ui_enabled: bool,
    pub transfer_enabled: bool,
    pub speed_tracker: Arc<Mutex<StreamSpeedTracker>>,
}

pub async fn start_api_server(
    options: StartApiOptions,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let StartApiOptions {
        addr,
        api_key,
        server_port,
        model_name,
        pid,
        mut shutdown_rx,
        host,
        tls_config,
        system_prompt_preset_name,
        web_search_config,
        log_callback,
        log_rx,
        ws_port,
        ws_auth,
        effective_ctx,
        chat_ui_enabled,
        transfer_enabled,
        speed_tracker,
    } = options;
    let bind = addr;
    let start_time = Instant::now();
    // No overall request timeout: it applies to the whole response, which
    // would cut off streaming (SSE) completions running longer than the
    // limit. Only bound the connect phase to llama-server.
    let client = Client::builder()
        .pool_max_idle_per_host(20)
        .connect_timeout(std::time::Duration::from_secs(30))
        .build()?;
    let state = ApiState {
        server_url: format!("http://{}:{}", clean_host(&host), server_port),
        server_host: clean_host(&host),
        server_port,
        api_key,
        model_name,
        pid,
        start_time,
        port: bind.port(),
        client,
        status_cache: Arc::new(RwLock::new(StatusCache {
            models: 0,
            cached_at: Instant::now() - std::time::Duration::from_secs(10),
            metrics: None,
            metrics_at: Instant::now() - std::time::Duration::from_secs(10),
            log_metrics: crate::backend::server_logs::ServerLogMetrics::default(),
            log_metrics_at: Instant::now() - std::time::Duration::from_secs(10),
            log_prev_line: None,
        })),
        log_rx,
        system_prompt_preset_name,
        web_search_config,
        log_callback,
        ws_port,
        ws_auth,
        effective_ctx,
        transfer_dir: std::env::var("LLM_MANAGER_TRANSFER_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                dirs::data_local_dir()
                    .unwrap_or_default()
                    .join("llm-manager")
                    .join("transfers")
            }),
        speed_tracker,
    };

    let allowed_origins: Arc<Vec<String>> = Arc::new({
        let mut origins = vec!["127.0.0.1".into(), "localhost".into()];
        if host != "127.0.0.1" && host != "localhost" && host != "0.0.0.0" {
            origins.push(host.clone());
        }
        origins
    });

    let api_key_clone = state.api_key.clone();
    let protocol = if tls_config.is_some() {
        "https"
    } else {
        "http"
    };
    info!(
        "API server starting on {protocol}://{} (proxying to http://127.0.0.1:{})",
        host, server_port
    );
    if api_key_clone.is_some() {
        info!("API key authentication is ENABLED");
    }

    let mut app = Router::new()
        // /health, /metrics, /chat stay open (no auth);
        // auth applies only to the proxied API routes below.
        .route("/health", get(health))
        .route("/metrics", get(proxy_streaming))
        .merge(
            Router::new()
                .route("/v1/chat/completions", post(proxy_streaming))
                .route("/v1/completions", post(proxy_streaming))
                .route("/v1/embeddings", post(proxy_streaming))
                .route("/v1/models", get(proxy_streaming))
                .route("/api/status", get(status))
                .route("/api/travel/render", post(travel_render))
                .fallback(proxy_streaming)
                .layer(axum::middleware::from_fn_with_state(
                    allowed_origins.clone(),
                    cors_middleware,
                ))
                .layer(axum::middleware::from_fn_with_state(
                    state.clone(),
                    auth_middleware,
                ))
                .layer(TraceLayer::new_for_http()),
        );

    // Web chat UI (/chat) is optional — only registered when enabled.
    if chat_ui_enabled {
        app = app
            .route("/chat", get(chat_handler))
            .route("/manifest.webmanifest", get(manifest_handler))
            .route("/icon.svg", get(icon_handler));
    }

    // File-transfer API (/api/transfer/...) is optional — only registered
    // when enabled. It inherits the auth middleware of the merged router.
    if transfer_enabled {
        let transfer_router = Router::new()
            .route("/api/transfer/upload", post(crate::serve_transfer::upload))
            .route("/api/transfer/list", get(crate::serve_transfer::list))
            .route(
                "/api/transfer/{id}/files",
                get(crate::serve_transfer::files),
            )
            .route("/api/agent/run", post(crate::serve_agent::run))
            .layer(axum::middleware::from_fn_with_state(
                state.clone(),
                auth_middleware,
            ))
            .layer(TraceLayer::new_for_http());
        app = app.merge(transfer_router);
        info!("File-transfer API is ENABLED (/api/transfer/...)");
    }

    let app = app
        .layer(axum::middleware::from_fn(security_headers))
        .with_state(state);

    match tls_config {
        Some(tls_cfg) => {
            let tls_listener = axum_server::bind_rustls(bind, tls_cfg);
            let shutdown_fut = async {
                let _ = shutdown_rx.wait_for(|v| *v).await;
            };
            tokio::select! {
                result = tls_listener.serve(app.into_make_service()) => result?,
                _ = shutdown_fut => {},
            };
        }
        None => {
            axum::serve(tokio::net::TcpListener::bind(bind).await?, app)
                .with_graceful_shutdown(async move {
                    let _ = shutdown_rx.wait_for(|v| *v).await;
                })
                .await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_delta_line_detection() {
        assert!(is_token_delta_line(
            r#"data: {"id":"1","choices":[{"index":0,"delta":{"content":"Hello"},"finish_reason":null}]}"#
        ));
        assert!(is_token_delta_line(
            r#"data: {"id":"1","choices":[{"index":0,"delta":{"reasoning":"hmm"},"finish_reason":null}]}"#
        ));
        // Role-only delta (content null) doesn't count.
        assert!(!is_token_delta_line(
            r#"data: {"id":"1","choices":[{"index":0,"delta":{"role":"assistant","content":null},"finish_reason":null}]}"#
        ));
        // Empty content doesn't count.
        assert!(!is_token_delta_line(
            r#"data: {"id":"1","choices":[{"index":0,"delta":{"content":""},"finish_reason":null}]}"#
        ));
        // Finish-only delta doesn't count.
        assert!(!is_token_delta_line(
            r#"data: {"id":"1","choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#
        ));
        // [DONE] doesn't count.
        assert!(!is_token_delta_line("data: [DONE]"));
        // Non-SSE lines don't count.
        assert!(!is_token_delta_line(": keep-alive"));
        assert!(!is_token_delta_line(""));
    }

    #[test]
    fn eval_gate_applies_rules() {
        // Toggle on + server enabled + plain text → evaluate.
        assert!(eval_gate_applies(true, true, Some("oui fait le")));
        // Server disabled → never evaluate.
        assert!(!eval_gate_applies(false, true, Some("hello")));
        // Toggle off → never evaluate.
        assert!(!eval_gate_applies(true, false, Some("hello")));
        // Explicit $web token → literal behavior, no evaluation.
        assert!(!eval_gate_applies(true, true, Some("$web latest news")));
        // Explicit $furl token (own line) → literal behavior, no evaluation.
        assert!(!eval_gate_applies(
            true,
            true,
            Some("$furl https://example.com")
        ));
        // Empty / whitespace / missing content → nothing to evaluate.
        assert!(!eval_gate_applies(true, true, Some("   ")));
        assert!(!eval_gate_applies(true, true, Some("")));
        assert!(!eval_gate_applies(true, true, None));
    }

    #[test]
    fn forwarded_header_filter() {
        // Client instruction and credential are never forwarded.
        assert!(!is_forwarded_header("x-web-search"));
        assert!(!is_forwarded_header("authorization"));
        // Hop-by-hop headers are dropped.
        assert!(!is_forwarded_header("connection"));
        assert!(!is_forwarded_header("host"));
        assert!(!is_forwarded_header("content-length"));
        // Regular headers pass through.
        assert!(is_forwarded_header("content-type"));
        assert!(is_forwarded_header("accept"));
        assert!(is_forwarded_header("x-custom"));
    }

    #[test]
    fn stream_tracker_counts_tokens() {
        let tracker = Arc::new(Mutex::new(StreamSpeedTracker::default()));
        let mut buf = Vec::new();
        let chunk = Bytes::from(
            "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\",\"content\":null}}]}\n\
             data: {\"choices\":[{\"delta\":{\"content\":\"A\"}}]}\n\
             data: {\"choices\":[{\"delta\":{\"content\":\"B\"}}]}\n",
        );
        count_stream_tokens(&mut buf, &chunk, &tracker, &mut None);
        let mut t = tracker.lock().unwrap();
        assert_eq!(t.token_count, 2);
        assert!(t.is_active());
        // Not enough span yet (< 300 ms) — no rate.
        assert!(t.rate().is_none());
    }

    #[test]
    fn stream_tracker_reassembles_split_lines() {
        let tracker = Arc::new(Mutex::new(StreamSpeedTracker::default()));
        let mut buf = Vec::new();
        // A token line split across two chunks.
        count_stream_tokens(
            &mut buf,
            &Bytes::from("data: {\"choices\":[{\"delta\":{\"cont"),
            &tracker,
            &mut None,
        );
        count_stream_tokens(
            &mut buf,
            &Bytes::from("ent\":\"Hi\"}}]}\n"),
            &tracker,
            &mut None,
        );
        let t = tracker.lock().unwrap();
        assert_eq!(t.token_count, 1);
    }

    #[test]
    fn stream_capture_writes_memory_record() {
        let path = std::env::temp_dir().join(format!(
            "llmtui-serve-capture-{}.jsonl",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let store = Arc::new(crate::backend::memory::MemoryStore::new_with_max(
            path.clone(),
            10,
        ));
        let mut capture = Some(AnswerCapture::new(
            store,
            "capital of France?".into(),
            vec!["http://x/1".into()],
            true,
        ));
        let tracker = Arc::new(Mutex::new(StreamSpeedTracker::default()));
        let mut buf = Vec::new();
        count_stream_tokens(
            &mut buf,
            &Bytes::from("data: {\"choices\":[{\"delta\":{\"content\":\"Paris.\"}}]}\n"),
            &tracker,
            &mut capture,
        );
        count_stream_tokens(
            &mut buf,
            &Bytes::from("data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n"),
            &tracker,
            &mut capture,
        );
        // Capture is dropped once the record is written.
        assert!(capture.is_none());
        let content = std::fs::read_to_string(&path).unwrap();
        let rec: serde_json::Value =
            serde_json::from_str(content.lines().next().unwrap()).unwrap();
        assert_eq!(rec["question"], "capital of France?");
        assert_eq!(rec["answer"], "Paris.");
        assert_eq!(rec["sources"][0], "http://x/1");
        assert_eq!(rec["used_web"], true);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn stream_tracker_reset() {
        let mut t = StreamSpeedTracker::default();
        t.on_token();
        t.on_token();
        assert!(t.is_active());
        t.reset();
        assert!(!t.is_active());
        assert_eq!(t.token_count, 0);
        assert!(t.rate().is_none());
    }

    #[test]
    fn stream_tracker_rate_over_window() {
        let mut t = StreamSpeedTracker::default();
        for _ in 0..20 {
            t.on_token();
        }
        std::thread::sleep(Duration::from_millis(400));
        let rate = t.rate().unwrap();
        // 20 tokens over ~400 ms → ~50 t/s; wide tolerance for slow CI.
        assert!(rate > 5.0 && rate < 200.0);
    }
}
