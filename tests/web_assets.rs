//! Integration test: the web chat ships its PWA assets.
//!
//! `/chat` references `/manifest.webmanifest` and `/icon.svg`, so those routes
//! must exist whenever the chat UI is enabled, and the manifest must point at
//! the chat page. A missing route would leave the browser with a broken
//! manifest (the page still loads, so this has to be asserted explicitly).
use std::sync::Arc;
use std::sync::Mutex;

use llm_manager::serve_api::{StartApiOptions, StreamSpeedTracker, WebSearchConfig, start_api_server};

async fn boot_chat_ui() -> (
    std::net::SocketAddr,
    tokio::task::JoinHandle<()>,
    tokio::sync::watch::Sender<bool>,
) {
    let port = {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        l.local_addr().unwrap().port()
    };
    let addr: std::net::SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
    let (tx, rx) = tokio::sync::watch::channel(false);
    let handle = tokio::spawn(async move {
        let _ = start_api_server(StartApiOptions {
            addr,
            api_key: None,
            server_port: 1,
            model_name: "test-model".to_string(),
            pid: 1,
            shutdown_rx: rx,
            host: "127.0.0.1".to_string(),
            tls_config: None,
            system_prompt_preset_name: String::new(),
            web_search_config: Arc::new(std::sync::RwLock::new(WebSearchConfig {
                engine: String::new(),
                engine_url: String::new(),
                enabled: false,
                api_key: None,
            })),
            log_callback: Arc::new(Mutex::new(None)),
            log_rx: None,
            ws_port: 0,
            ws_auth: None,
            effective_ctx: 4096,
            chat_ui_enabled: true,
            transfer_enabled: false,
            speed_tracker: Arc::new(Mutex::new(StreamSpeedTracker::default())),
        })
        .await;
    });
    for _ in 0..100 {
        if tokio::net::TcpStream::connect(addr).await.is_ok() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    (addr, handle, tx)
}

#[tokio::test]
async fn chat_page_ships_a_working_manifest_and_icon() {
    let (addr, _handle, _keep) = boot_chat_ui().await;
    let client = reqwest::Client::new();

    let manifest_resp = client
        .get(format!("http://{addr}/manifest.webmanifest"))
        .send()
        .await
        .unwrap();
    assert_eq!(manifest_resp.status(), 200, "manifest must be served");
    let ctype = manifest_resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    assert!(
        ctype.contains("manifest"),
        "manifest content type, got {ctype:?}"
    );
    let body = manifest_resp.text().await.unwrap();
    let manifest: serde_json::Value =
        serde_json::from_str(&body).expect("manifest must be valid JSON");
    assert_eq!(manifest["start_url"], "/chat", "manifest opens the chat");
    assert_eq!(manifest["display"], "standalone");
    assert_eq!(
        manifest["icons"][0]["src"], "/icon.svg",
        "manifest points at the served icon"
    );

    let icon_resp = client
        .get(format!("http://{addr}/icon.svg"))
        .send()
        .await
        .unwrap();
    assert_eq!(icon_resp.status(), 200, "icon must be served");
    let icon_ctype = icon_resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    assert!(
        icon_ctype.contains("svg"),
        "icon content type, got {icon_ctype:?}"
    );
    let icon = icon_resp.text().await.unwrap();
    assert!(icon.contains("<svg"), "icon is an SVG document");

    let chat = client
        .get(format!("http://{addr}/chat"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(
        chat.contains("rel=\"manifest\""),
        "chat page links its manifest"
    );
    assert!(
        chat.contains("name=\"theme-color\""),
        "chat page sets a theme colour"
    );
}
