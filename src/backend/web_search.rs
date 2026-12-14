use anyhow::{Context, Result};
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use tracing::info;

#[derive(Clone)]
pub struct SearchResult {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

/// Default base URL for the Searlo hosted search API.
pub const SEARLO_DEFAULT_BASE_URL: &str = "https://api.searlo.tech/api/v1";

// ---------------------------------------------------------------------------
// In-memory caching (process-lifetime, no external dependencies)
// ---------------------------------------------------------------------------

/// TTL for search results: a repeated identical query within 5 minutes skips
/// the network entirely.
const SEARCH_CACHE_TTL: Duration = Duration::from_secs(5 * 60);
/// TTL for fetched pages: a page fetched within 10 minutes is served from cache.
const PAGE_CACHE_TTL: Duration = Duration::from_secs(10 * 60);
/// Maximum entries per cache; the earliest-expiring entry is evicted beyond this.
const CACHE_MAX_ENTRIES: usize = 256;

/// Simple in-memory cache with per-entry TTL. Lazy expiry sweep on insert;
/// successes only (no negative caching).
struct TtlCache<T> {
    entries: Mutex<HashMap<String, (Instant, T)>>,
    ttl: Duration,
}

impl<T: Clone> TtlCache<T> {
    fn new(ttl: Duration) -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
            ttl,
        }
    }

    fn get(&self, key: &str) -> Option<T> {
        let mut map = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        match map.get(key) {
            Some((expires_at, value)) if *expires_at > Instant::now() => Some(value.clone()),
            Some(_) => {
                map.remove(key);
                None
            }
            None => None,
        }
    }

    fn insert(&self, key: String, value: T) {
        let mut map = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        // Lazy expiry sweep.
        map.retain(|_, (expires_at, _)| *expires_at > now);
        if map.len() >= CACHE_MAX_ENTRIES
            && let Some(victim) = map
                .iter()
                .min_by_key(|(_, (expires_at, _))| *expires_at)
                .map(|(k, _)| k.clone())
        {
            map.remove(&victim);
        }
        map.insert(key, (now + self.ttl, value));
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

/// Search results cache, keyed by engine + engine URL + max results + query.
static SEARCH_CACHE: LazyLock<TtlCache<(Vec<SearchResult>, Option<String>)>> =
    LazyLock::new(|| TtlCache::new(SEARCH_CACHE_TTL));

/// Fetched page cache, keyed by normalized URL (prefixed with the fetch kind).
static PAGE_CACHE: LazyLock<TtlCache<String>> = LazyLock::new(|| TtlCache::new(PAGE_CACHE_TTL));

/// Returns true if the message contains a standalone `$web` trigger.
///
/// Scans *all* occurrences, not just the last one: a message like
/// "search $web for X, but the $webui option is off" contains a valid
/// trigger even though the final `$web` match is inside `$webui`.
/// An occurrence counts as standalone when neither neighbouring character
/// is alphanumeric, so `$webui` or `check$thisweb` do not trigger.
pub fn needs_search(message: &str) -> bool {
    let mut start = 0;
    while let Some(rel) = message[start..].find("$web") {
        let i = start + rel;
        let before_ok = message[..i].chars().last().is_none_or(|c| !c.is_alphanumeric());
        let after_pos = i + "$web".len();
        let after_ok = message[after_pos..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric());
        if before_ok && after_ok {
            return true;
        }
        // `$web` cannot overlap itself (no `$` inside the pattern), so
        // advancing past the first char of a failed match is safe.
        start = i + 1;
    }
    false
}

const MAX_FETCH_URLS: usize = 5;

/// Extract explicitly requested fetch URLs marked with `$furl <url>`
/// lines (one per line, as appended by the orchestrate tool's `urls` param;
/// matched case-insensitively, so `$FURL` works too).
/// Bare URLs elsewhere in the message (file contents, tool output, docs)
/// are ignored on purpose — only URLs the user explicitly asked for are
/// fetched, so incidental links never trigger web-context injection.
pub fn extract_fetch_urls(message: &str) -> Vec<String> {
    // Compiled once; the pattern is a constant, so a failure is a bug, not a
    // runtime/network/parse condition — an `expect` here is intentional.
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r##"(?im)^\s*\$furl\s+(https?://[^\s<>\[\]()\"']+)\s*$"##)
            .expect("static regex should compile")
    });
    let re = &*RE;
    let mut seen = std::collections::HashSet::new();
    let mut urls = Vec::new();
    for cap in re.captures_iter(message) {
        let Some(m) = cap.get(1) else {
            continue;
        };
        let url = m.as_str().to_string();
        if seen.insert(url.clone()) {
            urls.push(url);
            if urls.len() >= MAX_FETCH_URLS {
                break;
            }
        }
    }
    urls
}

/// Run a web search. Returns the parsed results plus an optional compact
/// TOON (Token-Optimized Object Notation) rendering of those results when the
/// engine provides one (Searlo with `toon=true`) — it costs far fewer tokens
/// when injected into an LLM prompt.
pub async fn search_web(
    query: &str,
    max_results: usize,
    engine: &str,
    engine_url: &str,
    api_key: &str,
) -> Result<(Vec<SearchResult>, Option<String>)> {
    let cache_key = format!("{}|{}|{}|{}", engine, engine_url, max_results, query);
    if let Some(hit) = SEARCH_CACHE.get(&cache_key) {
        info!("Web search: cache hit for query '{}'", query);
        return Ok(hit);
    }

    let result = if engine == "searxng" && !engine_url.is_empty() {
        let results = search_searxng(engine_url, query, max_results, api_key).await?;
        (results, None)
    } else if engine == "searlo" && !api_key.is_empty() {
        search_searlo(engine_url, query, max_results, api_key).await?
    } else {
        (Vec::new(), None)
    };

    SEARCH_CACHE.insert(cache_key, result.clone());
    Ok(result)
}

async fn search_searxng(
    base_url: &str,
    query: &str,
    max_results: usize,
    api_key: &str,
) -> Result<Vec<SearchResult>> {
    validate_url(base_url)?;
    let client = &super::HTTP_CLIENT;
    let url = format!(
        "{}/search?q={}&format=json",
        base_url.trim_end_matches('/'),
        urlencoding::encode(query)
    );

    info!("Web search: SearXNG query: {}", url);

    let mut request = client
        .get(&url)
        .header(
            "User-Agent",
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36",
        );

    if !api_key.is_empty() {
        request = request.header("Authorization", format!("Bearer {}", api_key));
    }

    let response = request
        .send()
        .await
        .map_err(|e| anyhow::anyhow!("SearXNG search request failed: {}", e))?;

    let status = response.status();
    let body = response
        .text()
        .await
        .map_err(|e| anyhow::anyhow!("SearXNG response read failed: {}", e))?;

    if !body.starts_with('{') && !body.starts_with('[') {
        info!(
            "Web search: SearXNG returned non-JSON (status {}, body len {}): {}",
            status,
            body.len(),
            &body[..body.len().min(300)]
        );
    }

    let json: serde_json::Value = body
        .parse()
        .map_err(|e| anyhow::anyhow!("SearXNG response parse failed (status {}): {}", status, e))?;

    let results_array = json
        .get("results")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let search_results: Vec<SearchResult> = results_array
        .into_iter()
        .filter_map(|r| {
            let title = r
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let url = r
                .get("url")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let snippet = r
                .get("content")
                .or_else(|| r.get("snippet"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();

            if url.is_empty() || title.is_empty() {
                None
            } else {
                Some(SearchResult {
                    title,
                    url,
                    snippet,
                })
            }
        })
        .take(max_results)
        .collect();

    info!(
        "Web search: SearXNG returned {} results",
        search_results.len()
    );
    Ok(search_results)
}

/// Searlo search. Requests the TOON rendering alongside the JSON results
/// (`toon=true`) and returns `(results, toon)`.
async fn search_searlo(
    base_url: &str,
    query: &str,
    max_results: usize,
    api_key: &str,
) -> Result<(Vec<SearchResult>, Option<String>)> {
    let base = if base_url.trim().is_empty() {
        SEARLO_DEFAULT_BASE_URL
    } else {
        base_url
    };
    let client = &super::HTTP_CLIENT;
    let url = format!(
        "{}/search/web?q={}&limit={}&toon=true",
        base.trim_end_matches('/'),
        urlencoding::encode(query),
        max_results
    );

    info!("Web search: Searlo query: {}", url);

    let response = client
        .get(&url)
        .header(
            "User-Agent",
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36",
        )
        .header("x-api-key", api_key)
        .send()
        .await
        .map_err(|e| anyhow::anyhow!("Searlo search request failed: {}", e))?;

    let status = response.status();
    let body = response
        .text()
        .await
        .map_err(|e| anyhow::anyhow!("Searlo response read failed: {}", e))?;

    if !status.is_success() {
        anyhow::bail!(
            "Searlo search failed (HTTP {}): {}",
            status,
            &body[..body.len().min(300)]
        );
    }

    let json: serde_json::Value = body
        .parse()
        .map_err(|e| anyhow::anyhow!("Searlo response parse failed (status {}): {}", status, e))?;

    let results_array = json
        .get("organic")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let search_results: Vec<SearchResult> = results_array
        .into_iter()
        .filter_map(|r| {
            let title = r
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let url = r
                .get("link")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let snippet = r
                .get("snippet")
                .or_else(|| r.get("description"))
                .or_else(|| r.get("content"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();

            if url.is_empty() || title.is_empty() {
                None
            } else {
                Some(SearchResult {
                    title,
                    url,
                    snippet,
                })
            }
        })
        .take(max_results)
        .collect();

    // Compact TOON rendering of the results, when present — preferred for
    // prompt injection (≈60% fewer tokens than the markdown list).
    let toon = json
        .get("toon")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string());

    info!(
        "Web search: Searlo returned {} results (toon: {})",
        search_results.len(),
        toon.is_some()
    );
    Ok((search_results, toon))
}

/// Check if a web search engine is reachable and returns valid JSON.
pub async fn check_health(engine: &str, engine_url: &str, api_key: &str) -> Result<(), String> {
    if engine == "searlo" {
        let base = if engine_url.trim().is_empty() {
            SEARLO_DEFAULT_BASE_URL
        } else {
            engine_url
        };
        let url = format!("{}/search/web?q=test&limit=1", base.trim_end_matches('/'));
        let response = super::HTTP_CLIENT
            .get(&url)
            .header(
                "User-Agent",
                "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36",
            )
            .header("x-api-key", api_key)
            .timeout(std::time::Duration::from_secs(10))
            .send()
            .await
            .map_err(|e| format!("Connection failed: {}", e))?;

        if !response.status().is_success() {
            return Err(format!(
                "HTTP {}: {}",
                response.status(),
                response.status().canonical_reason().unwrap_or("Unknown")
            ));
        }

        let body = response
            .text()
            .await
            .map_err(|e| format!("Failed to read response: {}", e))?;

        return body
            .parse::<serde_json::Value>()
            .map(|_| ())
            .map_err(|e| format!("Invalid JSON response: {}", e));
    }

    let client = &super::HTTP_CLIENT;
    let url = format!(
        "{}/search?q=test&format=json",
        engine_url.trim_end_matches('/')
    );

    let mut request = client
        .get(&url)
        .header(
            "User-Agent",
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36",
        )
        .timeout(std::time::Duration::from_secs(10));

    if !api_key.is_empty() {
        request = request.header("Authorization", format!("Bearer {}", api_key));
    }

    let response = request
        .send()
        .await
        .map_err(|e| format!("Connection failed: {}", e))?;

    if !response.status().is_success() {
        return Err(format!(
            "HTTP {}: {}",
            response.status(),
            response.status().canonical_reason().unwrap_or("Unknown")
        ));
    }

    let body = response
        .text()
        .await
        .map_err(|e| format!("Failed to read response: {}", e))?;

    body.parse::<serde_json::Value>()
        .map(|_| ())
        .map_err(|e| format!("Invalid JSON response: {}", e))
}

pub fn is_wikipedia(url: &str) -> bool {
    url.contains("wikipedia.org")
}

/// Normalize a URL for cache keys and dedup comparison: the `url` crate
/// lowercases scheme and host and strips default ports; the fragment is
/// dropped explicitly. Path and query stay as-is (case-sensitive). Falls back
/// to the trimmed input when the URL does not parse.
pub fn normalize_url(url: &str) -> String {
    let trimmed = url.trim();
    match reqwest::Url::parse(trimmed) {
        Ok(mut parsed) => {
            parsed.set_fragment(None);
            parsed.to_string()
        }
        Err(_) => trimmed.to_string(),
    }
}

/// True if `url` (after normalization) matches any already-normalized excluded URL.
fn is_excluded_url(url: &str, excluded: &HashSet<String>) -> bool {
    !excluded.is_empty() && excluded.contains(&normalize_url(url))
}

fn extract_source_url(content: &str) -> Option<String> {
    content.split('\n').next().and_then(|line| {
        let line = line.trim_start_matches('#').trim();
        if let Some(stripped) = line.strip_prefix("[")
            && let Some(pos) = stripped.rfind("](")
        {
            // The URL ends at the first closing paren; anything after it
            // (trailing text on the line) is not part of the URL.
            let rest = &stripped[pos + 2..];
            let url = rest.split(')').next().unwrap_or(rest);
            let url = url.trim();
            if url.is_empty() {
                return None;
            }
            return Some(url.to_string());
        }
        None
    })
}

pub fn truncate_content(text: &str, max_chars: usize) -> String {
    if text.len() <= max_chars {
        text.to_string()
    } else {
        let truncated: String = text.chars().take(max_chars).collect();
        format!("{}...", truncated)
    }
}

fn clean_html_text(html: &str) -> String {
    use scraper::Html;
    let document = Html::parse_document(html);
    let root = document.root_element();
    let text: String = root.text().collect();
    collapse_whitespace(&text)
}

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_string()
}

pub async fn gather_search_context(
    query: &str,
    engine: &str,
    engine_url: &str,
    api_key: &str,
    exclude: &[String],
) -> Result<(String, Vec<String>)> {
    info!("Web search: gathering context for '{}'", query);

    let (search_results, toon) = search_web(query, 10, engine, engine_url, api_key).await?;
    if search_results.is_empty() {
        return Ok((String::new(), Vec::new()));
    }

    // Skip search results whose URL is already fetched explicitly (`$furl`),
    // so each page is fetched at most once per request.
    let excluded: HashSet<String> = exclude.iter().map(|u| normalize_url(u)).collect();

    // Prefer the engine's compact TOON rendering; fall back to a markdown list.
    let results_summary: String = toon.unwrap_or_else(|| {
        search_results
            .iter()
            .enumerate()
            .map(|(i, r)| format!("{}. **{}** - {}\n   {}", i + 1, r.title, r.url, r.snippet))
            .collect::<Vec<_>>()
            .join("\n\n")
    });

    let wikipedia_url: Option<String> = search_results
        .iter()
        .find(|r| is_wikipedia(&r.url) && !is_excluded_url(&r.url, &excluded))
        .map(|r| r.url.clone());

    let other_urls: Vec<String> = search_results
        .iter()
        .filter(|r| !is_wikipedia(&r.url) && !is_excluded_url(&r.url, &excluded))
        .take(5)
        .map(|r| r.url.clone())
        .collect();

    let mut tasks = Vec::new();

    if let Some(url) = wikipedia_url {
        tasks.push(tokio::spawn(
            async move { fetch_wikipedia_content(&url).await },
        ));
    }

    for url in other_urls {
        tasks.push(tokio::spawn(async move { fetch_other_content(&url).await }));
    }

    let mut context_parts = Vec::new();
    let mut sources = Vec::new();
    let mut failed_count = 0u32;
    let mut success_count = 0u32;

    let results = futures_util::future::join_all(tasks).await;
    for result in results {
        match result {
            Ok(Ok(content)) => {
                if content.is_empty() {
                    continue;
                }
                success_count += 1;
                if let Some(url) = extract_source_url(&content) {
                    sources.push(url);
                }
                context_parts.push(content);
            }
            Ok(Err(e)) => {
                info!("Web search: page fetch failed: {}", e);
                failed_count += 1;
            }
            Err(e) => {
                info!("Web search: task failed: {}", e);
                failed_count += 1;
            }
        }
    }

    info!(
        "Web search: fetch complete - {} succeeded, {} failed",
        success_count, failed_count
    );
    if context_parts.is_empty() {
        info!("Web search: no context gathered (all fetches failed or returned empty)");
        return Ok((String::new(), Vec::new()));
    }

    let context = format!(
        "## Search Results\n{}\n\n---\n\n## Web Context\n{}",
        results_summary,
        context_parts.join("\n\n---\n\n")
    );
    Ok((context, sources))
}

// ---------------------------------------------------------------------------
// SSRF-safe fetching
// ---------------------------------------------------------------------------

/// Maximum number of redirects [`safe_get`] follows per URL.
const MAX_REDIRECT_HOPS: usize = 5;

/// Browser-like User-Agent for arbitrary page fetches (many sites reject
/// generic/non-browser clients).
const BROWSER_USER_AGENT: &str =
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

/// Cache of validated DNS answers: host -> (pinned_at, IPs).
/// Populated by [`validate_url_ssrf_with_policy`] right before a fetch, so the
/// connection targets exactly the IPs that passed the blocklist check —
/// closing the DNS-rebinding (TOCTOU) window between validation and connect.
/// Bounded; oldest entries are evicted.
type PinnedDnsStore = HashMap<String, (Instant, Vec<IpAddr>)>;
static PINNED_DNS: LazyLock<Mutex<PinnedDnsStore>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

const PINNED_DNS_MAX: usize = 256;

fn pin_host(host: &str, ips: Vec<IpAddr>) {
    let mut map = PINNED_DNS.lock().unwrap_or_else(|e| e.into_inner());
    if map.len() >= PINNED_DNS_MAX
        && !map.contains_key(host)
        && let Some(victim) = map
            .iter()
            .min_by_key(|(_, (pinned_at, _))| *pinned_at)
            .map(|(k, _)| k.clone())
    {
        map.remove(&victim);
    }
    map.insert(host.to_string(), (Instant::now(), ips));
}

/// Returns the pinned addresses for `host` with port 0. hyper-util replaces
/// port 0 with the URL's port (or the scheme default), so the resolver does
/// not need to know the port.
fn pinned_addrs(host: &str) -> Option<Vec<SocketAddr>> {
    let map = PINNED_DNS.lock().unwrap_or_else(|e| e.into_inner());
    map.get(host).map(|(_, ips)| {
        ips.iter()
            .map(|ip| SocketAddr::new(*ip, 0))
            .collect()
    })
}

/// DNS resolver that returns pre-validated IPs for hosts that passed
/// [`validate_url_ssrf_with_policy`], falling back to system resolution for
/// everything else. TLS is unaffected: SNI and certificate validation still
/// use the hostname — only the connect-to IP is pinned.
#[derive(Debug)]
struct PinningResolver;

impl Resolve for PinningResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_string();
        let pinned = pinned_addrs(&host);
        Box::pin(async move {
            if let Some(ips) = pinned {
                let addrs: Addrs = Box::new(ips.into_iter());
                return Ok(addrs);
            }
            // Fallback: system resolution (port 0 — hyper-util fills in the
            // real port).
            let looked_up = tokio::net::lookup_host((host.as_str(), 0u16))
                .await
                .map_err(|e| anyhow::anyhow!("DNS resolution failed for '{}': {}", host, e))?;
            let addrs: Addrs = Box::new(looked_up.collect::<Vec<_>>().into_iter());
            Ok(addrs)
        })
    }
}

/// Client for fetching arbitrary (search-engine- or user-supplied) URLs.
/// Redirects are NOT followed automatically — [`safe_get`] re-validates each
/// hop — and DNS answers are pinned via [`PinningResolver`].
static SAFE_HTTP_CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .user_agent(super::USER_AGENT)
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .dns_resolver(Arc::new(PinningResolver))
        .build()
        .expect("failed to build safe HTTP client")
});

/// SSRF policy for a single safe fetch. Production code uses
/// [`FetchPolicy::default`] (no exemptions). Tests may exempt specific hosts
/// (e.g. the loopback test server) via [`FetchPolicy::with_allowed_host`].
#[derive(Debug, Default)]
struct FetchPolicy {
    /// Hosts exempt from the IP blocklist check (matched case-insensitively
    /// against the URL host).
    allowed_hosts: HashSet<String>,
}

impl FetchPolicy {
    #[cfg(test)]
    fn with_allowed_host(mut self, host: &str) -> Self {
        self.allowed_hosts.insert(host.to_lowercase());
        self
    }

    fn is_exempt(&self, host: &str) -> bool {
        self.allowed_hosts.iter().any(|h| h == host)
    }
}

/// Fetch a URL with per-hop SSRF validation. The client uses
/// `redirect(Policy::none())`; each 3xx `Location` is resolved against the
/// current URL, re-validated (scheme + DNS + IP blocklist + pinning) and
/// fetched again — up to [`MAX_REDIRECT_HOPS`] times. This closes both the
/// redirect-based SSRF bypass (public URL redirecting to a private host) and
/// the DNS-rebinding window (the connect target is pinned to the validated IP).
async fn safe_get(
    url: &str,
    policy: &FetchPolicy,
    timeout: Duration,
) -> Result<reqwest::Response> {
    let mut current = url.to_string();
    for hop in 0..=MAX_REDIRECT_HOPS {
        validate_url_ssrf_with_policy(&current, policy).await?;

        let response = SAFE_HTTP_CLIENT
            .get(&current)
            .header("User-Agent", BROWSER_USER_AGENT)
            .timeout(timeout)
            .send()
            .await
            .with_context(|| {
                format!(
                    "Failed to fetch page (timeout {}s): {}",
                    timeout.as_secs(),
                    current
                )
            })?;

        if !response.status().is_redirection() {
            return Ok(response);
        }

        let Some(location) = response.headers().get(reqwest::header::LOCATION) else {
            anyhow::bail!("Redirect response without Location header: {}", current);
        };
        let location = location.to_str().map_err(|e| {
            anyhow::anyhow!("Invalid Location header on redirect from '{}': {}", current, e)
        })?;
        let next = reqwest::Url::parse(&current)
            .map_err(|e| anyhow::anyhow!("Invalid URL '{}': {}", current, e))?
            .join(location)
            .map_err(|e| {
                anyhow::anyhow!(
                    "Invalid redirect target '{}' from '{}': {}",
                    location,
                    current,
                    e
                )
            })?;

        info!("Web search: redirect hop {} -> {}", hop + 1, next);
        current = next.to_string();
    }
    anyhow::bail!(
        "Too many redirects (more than {} hops): {}",
        MAX_REDIRECT_HOPS,
        url
    )
}

fn validate_url(url: &str) -> Result<()> {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        anyhow::bail!("URL scheme not allowed: {}", url);
    }
    Ok(())
}

/// Check if an IP address is in a blocked range (private, loopback, link-local,
/// unspecified, or cloud metadata). Used to prevent SSRF.
fn is_blocked_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            // 127.0.0.0/8 loopback
            v4.is_loopback()
                // 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16 private
                || v4.is_private()
                // 169.254.0.0/16 link-local (cloud metadata)
                || v4.is_link_local()
                // 0.0.0.0/8 unspecified
                || v4.is_unspecified()
                // 100.64.0.0/10 carrier-grade NAT
                || (v4.octets()[0] == 100 && v4.octets()[1] >= 64 && v4.octets()[1] <= 127)
                // 192.0.0.0/24 IETF reserved
                || (v4.octets()[0] == 192 && v4.octets()[1] == 0)
                // 198.18.0.0/15 benchmarking
                || (v4.octets()[0] == 198 && (v4.octets()[1] == 18 || v4.octets()[1] == 19))
                // 240.0.0.0/4 reserved
                || (v4.octets()[0] & 0xF0) == 0xF0
        }
        std::net::IpAddr::V6(v6) => {
            // ::1 loopback
            v6.is_loopback()
                // :: unspecified
                || v6.is_unspecified()
                // fe80::/10 link-local
                || (v6.segments()[0] & 0xFFC0) == 0xFE80
                // fc00::/7 unique local
                || (v6.segments()[0] & 0xFE00) == 0xFC00
                // ::ffff:0:0/96 IPv4-mapped — check embedded IPv4
                || (v6.to_ipv4_mapped().map(|v4| is_blocked_ip(v4.into())).unwrap_or(false))
        }
    }
}

/// Validate a URL for SSRF: scheme check + hostname resolution + IP block check.
/// Resolves the hostname and rejects if any resolved IP is in a blocked range.
/// Production fetches go through [`safe_get`], which validates per hop; this
/// wrapper remains for direct validation (tests).
#[cfg(test)]
async fn validate_url_ssrf(url: &str) -> Result<()> {
    validate_url_ssrf_with_policy(url, &FetchPolicy::default()).await
}

/// Same as [`validate_url_ssrf`], but with an explicit policy (tests use it to
/// exempt the loopback test server). Validated IPs are pinned in
/// [`PINNED_DNS`], so the subsequent fetch connects to exactly these addresses.
async fn validate_url_ssrf_with_policy(url: &str, policy: &FetchPolicy) -> Result<()> {
    validate_url(url)?;
    let parsed =
        reqwest::Url::parse(url).map_err(|e| anyhow::anyhow!("Invalid URL '{}': {}", url, e))?;
    let host = parsed
        .host_str()
        .ok_or_else(|| anyhow::anyhow!("URL has no host: {}", url))?;

    // If host is already an IP literal, check it directly. IP-literal hosts
    // skip DNS resolution entirely, so no pinning is needed.
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        if !policy.is_exempt(host) && is_blocked_ip(ip) {
            anyhow::bail!("Blocked IP address (SSRF protection): {}", host);
        }
        return Ok(());
    }

    // Strip port if present for lookup.
    let port = parsed.port_or_known_default().unwrap_or(80);

    let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((host, port))
        .await
        .map_err(|e| anyhow::anyhow!("DNS resolution failed for '{}': {}", host, e))?
        .collect();

    if !policy.is_exempt(host) {
        for resolved in &addrs {
            if is_blocked_ip(resolved.ip()) {
                anyhow::bail!(
                    "Blocked IP address (SSRF protection): {} resolves to {}",
                    host,
                    resolved.ip()
                );
            }
        }
    }

    // Pin the validated answers so the fetch below connects to exactly these IPs.
    pin_host(host, addrs.iter().map(|a| a.ip()).collect());
    Ok(())
}

/// Fetch a set of URLs concurrently, extract main content from each.
/// Returns (combined_context, sources). Failed/blocked URLs are skipped and counted.
pub async fn fetch_urls_context(urls: &[String]) -> (String, Vec<String>, u32, u32) {
    if urls.is_empty() {
        return (String::new(), Vec::new(), 0, 0);
    }
    info!("Web fetch: fetching {} URL(s)", urls.len());

    let tasks: Vec<_> = urls
        .iter()
        .map(|url| {
            let url = url.clone();
            tokio::spawn(async move { fetch_other_content(&url).await })
        })
        .collect();

    let mut context_parts = Vec::new();
    let mut sources = Vec::new();
    let mut failed_count = 0u32;
    let mut success_count = 0u32;

    let results = futures_util::future::join_all(tasks).await;
    for result in results {
        match result {
            Ok(Ok(content)) => {
                if content.is_empty() {
                    continue;
                }
                success_count += 1;
                if let Some(url) = extract_source_url(&content) {
                    sources.push(url);
                }
                context_parts.push(content);
            }
            Ok(Err(e)) => {
                info!("Web fetch: page fetch failed: {}", e);
                failed_count += 1;
            }
            Err(e) => {
                info!("Web fetch: task failed: {}", e);
                failed_count += 1;
            }
        }
    }

    info!(
        "Web fetch: complete - {} succeeded, {} failed",
        success_count, failed_count
    );

    let context = if context_parts.is_empty() {
        String::new()
    } else {
        format!("## Fetched Pages\n{}", context_parts.join("\n\n---\n\n"))
    };

    (context, sources, success_count, failed_count)
}

async fn fetch_wikipedia_content(url: &str) -> Result<String> {
    use scraper::{Html, Selector};
    let cache_key = format!("w|{}", normalize_url(url));
    if let Some(hit) = PAGE_CACHE.get(&cache_key) {
        info!("Web search: page cache hit: {}", url);
        return Ok(hit);
    }
    info!("Web search: fetching Wikipedia: {}", url);

    let html = safe_get(url, &FetchPolicy::default(), Duration::from_secs(5))
        .await?
        .text()
        .await
        .context(format!("Failed to read Wikipedia content: {}", url))?;

    let document = Html::parse_document(&html);

    let title_selector =
        Selector::parse("#firstHeading").map_err(|e| anyhow::anyhow!("Selector error: {}", e))?;
    let content_selector = Selector::parse("#mw-content-text")
        .map_err(|e| anyhow::anyhow!("Selector error: {}", e))?;

    let title = document
        .select(&title_selector)
        .next()
        .and_then(|n| n.text().next())
        .unwrap_or("Unknown")
        .trim()
        .to_string();

    let content_text = if let Some(content_div) = document.select(&content_selector).next() {
        let text = content_div.text().collect::<Vec<_>>().join("\n");
        let text = collapse_whitespace(&text);
        truncate_content(&text, 2000)
    } else {
        clean_html_text(&html)
    };

    let content = format!("## [{}]({})\n\n{}", title, url, content_text);
    PAGE_CACHE.insert(cache_key, content.clone());
    Ok(content)
}

async fn fetch_other_content(url: &str) -> Result<String> {
    use scraper::{Html, Selector};
    let cache_key = format!("p|{}", normalize_url(url));
    if let Some(hit) = PAGE_CACHE.get(&cache_key) {
        info!("Web search: page cache hit: {}", url);
        return Ok(hit);
    }
    info!("Web search: fetching page: {}", url);

    let response = safe_get(url, &FetchPolicy::default(), Duration::from_secs(10)).await?;

    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    if content_type.contains("pdf") || url.ends_with(".pdf") {
        return Err(anyhow::anyhow!("Skipping PDF URL: {}", url));
    }

    let max_bytes: u64 = 5 * 1024 * 1024;
    let content_length = response
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    if let Some(cl) = content_length
        && cl > max_bytes
    {
        return Err(anyhow::anyhow!(
            "Page too large ({} bytes, max {}): {}",
            cl,
            max_bytes,
            url
        ));
    }

    let bytes = response
        .bytes()
        .await
        .context(format!("Failed to read page content: {}", url))?;

    if bytes.len() > max_bytes as usize {
        return Err(anyhow::anyhow!(
            "Page too large ({} bytes, max {}): {}",
            bytes.len(),
            max_bytes,
            url
        ));
    }

    let html = String::from_utf8_lossy(&bytes).to_string();

    if html.len() < 500 {
        return Err(anyhow::anyhow!(
            "Page too short ({} bytes), likely blocked or empty: {}",
            html.len(),
            url
        ));
    }

    let lower_html = html.to_lowercase();
    if lower_html.contains("attention required")
        || lower_html.contains("access denied")
        || lower_html.contains("enable javascript")
        || lower_html.contains("challenge-error")
        || lower_html.contains("reference #")
    {
        return Err(anyhow::anyhow!(
            "Page blocked by Cloudflare or security filter: {}",
            url
        ));
    }

    let document = Html::parse_document(&html);

    let title_selector =
        Selector::parse("title").map_err(|e| anyhow::anyhow!("Selector error: {}", e))?;

    let title = document
        .select(&title_selector)
        .next()
        .and_then(|n| n.text().next())
        .map(|s| s.to_string())
        .unwrap_or_else(|| url.to_string())
        .trim()
        .to_string();

    let text = extract_main_content(&document, url);
    let text = truncate_content(&text, 3000);

    info!(
        "Web search: fetched {} from {} ({} chars)",
        title,
        url,
        text.len()
    );

    let content = format!("## [{}]({})\n\n{}", title, url, text);
    PAGE_CACHE.insert(cache_key, content.clone());
    Ok(content)
}

fn extract_main_content(document: &scraper::Html, url: &str) -> String {
    use scraper::Selector;

    // Try GitHub issue/pr content first
    if url.contains("github.com") {
        if let Ok(selector) = Selector::parse(".markdown-body") {
            let text: String = document
                .select(&selector)
                .flat_map(|el| el.text())
                .collect();
            let collapsed = collapse_whitespace(&text);
            if !collapsed.is_empty() {
                return collapsed;
            }
        }
        if let Ok(selector) = Selector::parse(".timeline-comment") {
            let text: String = document
                .select(&selector)
                .flat_map(|el| el.text())
                .collect();
            let collapsed = collapse_whitespace(&text);
            if !collapsed.is_empty() {
                return collapsed;
            }
        }
    }

    // Try common article/content selectors
    let selectors = [
        ".post-content",
        ".article-content",
        ".entry-content",
        ".content",
        "#content",
        "article",
        ".post",
        ".article",
    ];
    for sel in &selectors {
        if let Ok(selector) = Selector::parse(sel) {
            let text: String = document
                .select(&selector)
                .flat_map(|el| el.text())
                .collect();
            let collapsed = collapse_whitespace(&text);
            if collapsed.len() > 200 {
                return collapsed;
            }
        }
    }

    // Fallback: extract text from specific content-bearing elements only
    let content_selectors = [
        "p",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "li",
        "td",
        "th",
        "blockquote",
    ];
    let mut text_parts = Vec::new();
    for sel in &content_selectors {
        if let Ok(selector) = Selector::parse(sel) {
            let text: String = document
                .select(&selector)
                .filter_map(|el| el.text().next())
                .collect::<Vec<_>>()
                .join(" ");
            if !text.trim().is_empty() {
                text_parts.push(text);
            }
        }
    }

    collapse_whitespace(&text_parts.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    #[test]
    fn extract_source_url_plain_link() {
        assert_eq!(
            extract_source_url("[Source](https://example.com/article)"),
            Some("https://example.com/article".to_string())
        );
    }

    #[test]
    fn extract_source_url_trailing_text_stripped() {
        assert_eq!(
            extract_source_url("[Source](https://example.com/article) some trailing text"),
            Some("https://example.com/article".to_string())
        );
    }

    #[test]
    fn extract_source_url_heading_prefix() {
        assert_eq!(
            extract_source_url("## [Docs](https://example.com/docs)"),
            Some("https://example.com/docs".to_string())
        );
    }

    #[test]
    fn extract_source_url_no_link() {
        assert_eq!(extract_source_url("plain text without a link"), None);
    }

    #[test]
    fn extract_source_url_empty_url() {
        assert_eq!(extract_source_url("[Source]()"), None);
    }

    #[test]
    fn needs_search_standalone_at_start() {
        assert!(needs_search("$web find info"));
    }

    #[test]
    fn needs_search_standalone_in_middle() {
        assert!(needs_search("hello $web world"));
    }

    #[test]
    fn needs_search_standalone_at_end() {
        assert!(needs_search("search $web"));
    }

    #[test]
    fn needs_search_not_in_webui() {
        assert!(!needs_search("using llama.cpp webui"));
    }

    #[test]
    fn needs_search_not_in_compound() {
        assert!(!needs_search("sounds like $webui do not work"));
    }

    #[test]
    fn needs_search_standalone_after_webui() {
        assert!(needs_search("sounds like $web do not work"));
    }

    #[test]
    fn needs_search_with_punctuation() {
        assert!(!needs_search("check$thisweb"));
        assert!(needs_search("$web."));
        assert!(needs_search("$web,"));
        assert!(needs_search("ask $web?"));
    }

    #[test]
    fn needs_search_valid_trigger_before_webui() {
        // The last `$web` match is inside `$webui`; the earlier standalone
        // `$web` must still trigger. (Regression: only the last occurrence
        // used to be inspected, silently ignoring the valid trigger.)
        assert!(needs_search("search $web for X, but the $webui option is off"));
    }

    #[test]
    fn needs_search_standalone_then_compound() {
        assert!(needs_search("$web query, see $webui docs"));
    }

    #[test]
    fn needs_search_all_occurrences_compound() {
        assert!(!needs_search("$webui and $webui again"));
    }

    #[test]
    fn extract_fetch_urls_single() {
        let msg = "review this\n$furl https://example.com/page";
        let urls = extract_fetch_urls(msg);
        assert_eq!(urls, vec!["https://example.com/page".to_string()]);
    }

    #[test]
    fn extract_fetch_urls_multiple_dedupes() {
        let msg = "$furl https://one.com/x\n$FURL https://two.com/y\n$furl https://one.com/x";
        let urls = extract_fetch_urls(msg);
        assert_eq!(
            urls,
            vec![
                "https://one.com/x".to_string(),
                "https://two.com/y".to_string()
            ]
        );
    }

    #[test]
    fn extract_fetch_urls_ignores_bare_urls() {
        // Bare URLs in file contents / tool output must never trigger a fetch.
        assert!(extract_fetch_urls("see https://example.com/page for info").is_empty());
        assert!(extract_fetch_urls("a https://one.com/x and https://two.com/y").is_empty());
    }

    #[test]
    fn extract_fetch_urls_ignores_malformed_markers() {
        assert!(extract_fetch_urls("$furl ftp://files.example.com/x").is_empty());
        assert!(extract_fetch_urls("$furl").is_empty());
        assert!(extract_fetch_urls("prefix $furl https://example.com").is_empty());
    }

    #[test]
    fn extract_fetch_urls_caps_at_five() {
        let msg = (1..=7)
            .map(|i| format!("$furl https://s{i}.com/x"))
            .collect::<Vec<_>>()
            .join("\n");
        let urls = extract_fetch_urls(&msg);
        assert_eq!(urls.len(), 5);
    }

    #[test]
    fn is_blocked_ip_loopback_v4() {
        assert!(is_blocked_ip("127.0.0.1".parse().unwrap()));
        assert!(is_blocked_ip("127.255.0.1".parse().unwrap()));
    }

    #[test]
    fn is_blocked_ip_private_v4() {
        assert!(is_blocked_ip("10.0.0.1".parse().unwrap()));
        assert!(is_blocked_ip("172.16.0.1".parse().unwrap()));
        assert!(is_blocked_ip("192.168.1.1".parse().unwrap()));
    }

    #[test]
    fn is_blocked_ip_link_local_v4() {
        assert!(is_blocked_ip("169.254.169.254".parse().unwrap()));
    }

    #[test]
    fn is_blocked_ip_unspecified() {
        assert!(is_blocked_ip("0.0.0.0".parse().unwrap()));
        assert!(is_blocked_ip("::".parse().unwrap()));
    }

    #[test]
    fn is_blocked_ip_loopback_v6() {
        assert!(is_blocked_ip("::1".parse().unwrap()));
    }

    #[test]
    fn is_blocked_ip_unique_local_v6() {
        assert!(is_blocked_ip("fc00::1".parse().unwrap()));
        assert!(is_blocked_ip("fd12::1".parse().unwrap()));
    }

    #[test]
    fn is_blocked_ip_link_local_v6() {
        assert!(is_blocked_ip("fe80::1".parse().unwrap()));
    }

    #[test]
    fn is_blocked_ip_carrier_grade_nat() {
        assert!(is_blocked_ip("100.64.0.1".parse().unwrap()));
        assert!(is_blocked_ip("100.127.255.255".parse().unwrap()));
    }

    #[test]
    fn is_blocked_ip_ipv4_mapped_v6() {
        assert!(is_blocked_ip("::ffff:127.0.0.1".parse().unwrap()));
        assert!(is_blocked_ip("::ffff:10.0.0.1".parse().unwrap()));
    }

    #[test]
    fn is_not_blocked_ip_public() {
        assert!(!is_blocked_ip("8.8.8.8".parse().unwrap()));
        assert!(!is_blocked_ip("1.1.1.1".parse().unwrap()));
        assert!(!is_blocked_ip("93.184.216.34".parse().unwrap()));
        assert!(!is_blocked_ip("2606:4700:4700::1111".parse().unwrap()));
    }

    #[tokio::test]
    async fn validate_url_ssrf_blocks_loopback() {
        let result = validate_url_ssrf("http://127.0.0.1/admin").await;
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("SSRF"));
    }

    #[tokio::test]
    async fn validate_url_ssrf_blocks_localhost() {
        let result = validate_url_ssrf("http://localhost:8080/").await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn validate_url_ssrf_blocks_cloud_metadata() {
        let result = validate_url_ssrf("http://169.254.169.254/latest/meta-data/").await;
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("SSRF"));
    }

    #[tokio::test]
    async fn validate_url_ssrf_blocks_private() {
        let result = validate_url_ssrf("http://192.168.1.1/").await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn validate_url_ssrf_blocks_ipv6_loopback() {
        let result = validate_url_ssrf("http://[::1]/").await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn validate_url_ssrf_rejects_non_http() {
        let result = validate_url_ssrf("ftp://example.com/").await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn validate_url_ssrf_allows_public_ip() {
        let result = validate_url_ssrf("http://8.8.8.8/").await;
        assert!(result.is_ok());
    }

    // -----------------------------------------------------------------------
    // SSRF-safe fetching (safe_get / PinningResolver)
    // -----------------------------------------------------------------------

    /// Spawns a small HTTP server on 127.0.0.1:0 with redirect routes and
    /// returns the bound port.
    async fn spawn_redirect_server() -> u16 {
        use axum::http::StatusCode;
        use axum::response::IntoResponse;
        use axum::routing::get;
        use axum::Router;

        async fn start() -> impl IntoResponse {
            (StatusCode::FOUND, [(axum::http::header::LOCATION, "/middle")])
        }
        async fn middle() -> impl IntoResponse {
            (StatusCode::FOUND, [(axum::http::header::LOCATION, "/end")])
        }
        async fn end() -> &'static str {
            "final-body"
        }
        async fn to_private() -> impl IntoResponse {
            (
                StatusCode::FOUND,
                [(axum::http::header::LOCATION, "http://192.168.1.1/steal")],
            )
        }
        async fn loop_() -> impl IntoResponse {
            (StatusCode::FOUND, [(axum::http::header::LOCATION, "/loop")])
        }

        let app = Router::new()
            .route("/start", get(start))
            .route("/middle", get(middle))
            .route("/end", get(end))
            .route("/toprivate", get(to_private))
            .route("/loop", get(loop_));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        port
    }

    /// Policy exempting the loopback test server from the SSRF blocklist.
    fn test_policy() -> FetchPolicy {
        FetchPolicy::default().with_allowed_host("127.0.0.1")
    }

    #[tokio::test]
    async fn safe_get_follows_redirect_chain() {
        let port = spawn_redirect_server().await;
        let response = safe_get(
            &format!("http://127.0.0.1:{}/start", port),
            &test_policy(),
            Duration::from_secs(5),
        )
        .await
        .expect("redirect chain should be followed");
        assert_eq!(response.text().await.unwrap(), "final-body");
    }

    #[tokio::test]
    async fn safe_get_blocks_redirect_to_private_ip() {
        let port = spawn_redirect_server().await;
        let err = safe_get(
            &format!("http://127.0.0.1:{}/toprivate", port),
            &test_policy(),
            Duration::from_secs(5),
        )
        .await
        .unwrap_err();
        assert!(
            err.to_string().contains("SSRF"),
            "expected SSRF block, got: {}",
            err
        );
    }

    #[tokio::test]
    async fn safe_get_errors_on_redirect_loop() {
        let port = spawn_redirect_server().await;
        let err = safe_get(
            &format!("http://127.0.0.1:{}/loop", port),
            &test_policy(),
            Duration::from_secs(5),
        )
        .await
        .unwrap_err();
        assert!(
            err.to_string().contains("Too many redirects"),
            "expected hop-limit error, got: {}",
            err
        );
    }

    #[tokio::test]
    async fn pinning_resolver_returns_pinned_ips() {
        pin_host("pinned-test.invalid", vec!["93.184.216.34".parse().unwrap()]);
        let name = reqwest::dns::Name::from_str("pinned-test.invalid").unwrap();
        let addrs: Vec<_> = PinningResolver.resolve(name).await.unwrap().collect();
        assert_eq!(
            addrs,
            vec![SocketAddr::new("93.184.216.34".parse().unwrap(), 0)]
        );
    }

    #[tokio::test]
    async fn pinning_resolver_falls_back_to_system() {
        // "localhost" is never pinned by any test, so the system resolver must answer.
        let name = reqwest::dns::Name::from_str("localhost").unwrap();
        let addrs: Vec<_> = PinningResolver.resolve(name).await.unwrap().collect();
        assert!(!addrs.is_empty());
        assert!(addrs.iter().all(|a| a.ip().is_loopback()));
    }

    // -----------------------------------------------------------------------
    // Caching
    // -----------------------------------------------------------------------

    #[tokio::test]
    async fn ttl_cache_hit_and_expiry() {
        let cache: TtlCache<u32> = TtlCache::new(Duration::from_millis(50));
        cache.insert("k".to_string(), 7);
        assert_eq!(cache.get("k"), Some(7));
        tokio::time::sleep(Duration::from_millis(80)).await;
        assert_eq!(cache.get("k"), None);
    }

    #[test]
    fn ttl_cache_evicts_at_cap() {
        let cache: TtlCache<u32> = TtlCache::new(Duration::from_secs(60));
        for i in 0..CACHE_MAX_ENTRIES as u32 {
            cache.insert(format!("k{}", i), i);
        }
        assert_eq!(cache.len(), CACHE_MAX_ENTRIES);
        cache.insert("overflow".to_string(), u32::MAX);
        assert_eq!(cache.len(), CACHE_MAX_ENTRIES);
        assert_eq!(cache.get("overflow"), Some(u32::MAX));
    }

    // -----------------------------------------------------------------------
    // URL normalization / dedup
    // -----------------------------------------------------------------------

    #[test]
    fn normalize_url_lowercase_scheme_host_drop_fragment() {
        assert_eq!(
            normalize_url("HTTPS://Example.COM/Path#section"),
            "https://example.com/Path"
        );
    }

    #[test]
    fn normalize_url_strips_default_port() {
        assert_eq!(
            normalize_url("https://example.com:443/x"),
            "https://example.com/x"
        );
        assert_eq!(
            normalize_url("http://example.com:80/x"),
            "http://example.com/x"
        );
    }

    #[test]
    fn normalize_url_keeps_path_case_and_query() {
        assert_eq!(
            normalize_url("https://example.com/Search?q=Rust#x"),
            "https://example.com/Search?q=Rust"
        );
    }

    #[test]
    fn normalize_url_falls_back_on_parse_failure() {
        assert_eq!(normalize_url("  not a url  "), "not a url");
    }

    #[test]
    fn is_excluded_url_matches_after_normalization() {
        let excluded: HashSet<String> = [normalize_url("https://Example.com/a#top")]
            .into_iter()
            .collect();
        assert!(is_excluded_url("https://example.com/a", &excluded));
        // Different query -> different page -> not excluded.
        assert!(!is_excluded_url("https://example.com/a?x=1", &excluded));
        assert!(!is_excluded_url("https://example.com/b", &excluded));
    }
}
