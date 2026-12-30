use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::sse::{Event, KeepAlive, Sse},
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use futures_util::stream::Stream;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::sync::{mpsc, RwLock};
use tokio_stream::wrappers::ReceiverStream;
use tower_http::cors::{Any, CorsLayer};
use uuid::Uuid;

type SseSender = mpsc::Sender<Result<Event, Infallible>>;

#[derive(Clone)]
pub struct McpState {
    pub app_handle: Option<tauri::AppHandle>,
    pub sessions: Arc<RwLock<HashMap<String, SseSender>>>,
    pub pending_contents: Arc<RwLock<HashMap<String, tokio::sync::oneshot::Sender<String>>>>,
}

#[derive(Deserialize)]
pub struct MessageQuery {
    #[serde(rename = "sessionId")]
    pub session_id: Option<String>,
}

#[derive(Deserialize)]
pub struct InternalContentQuery {
    #[serde(rename = "reqId")]
    pub req_id: Option<String>,
}

pub fn create_app(state: McpState) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    Router::new()
        .route("/sse", get(handle_sse))
        .route("/events", get(handle_events))
        .route("/message", post(handle_message))
        .route("/mcp", get(handle_mcp_help).post(handle_mcp))
        .route("/internal/content", post(handle_internal_content))
        .route("/webpush/subscribe", post(handle_webpush_subscribe))
        .layer(cors)
        .with_state(state)
}

async fn handle_webpush_subscribe(
    State(state): State<McpState>,
    Json(body): Json<serde_json::Value>,
) -> impl axum::response::IntoResponse {
    use tauri::Manager;
    let origin = body["origin"].as_str().unwrap_or("").to_string();
    let Some(app) = state.app_handle.as_ref() else {
        return (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "AppHandle not ready" })),
        );
    };
    let wp_state = app.state::<std::sync::Arc<crate::webpush::WebPushState>>();
    match crate::webpush::webpush_subscribe(wp_state, origin).await {
        Ok(sub) => (axum::http::StatusCode::OK, Json(serde_json::json!(sub))),
        Err(e) => (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        ),
    }
}

pub fn start_mcp_server(app_handle: tauri::AppHandle) {
    std::thread::spawn(move || {
        let rt = match tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => {
                eprintln!("[MCP] Failed to create Tokio runtime: {}", e);
                return;
            }
        };

        rt.block_on(async move {
            let state = McpState {
                app_handle: Some(app_handle),
                sessions: Arc::new(RwLock::new(HashMap::new())),
                pending_contents: Arc::new(RwLock::new(HashMap::new())),
            };

            let app = create_app(state);
            let addr = SocketAddr::from(([127, 0, 0, 1], 3567));
            eprintln!("[MCP] Starting MCP Server on http://{}", addr);

            let listener = match tokio::net::TcpListener::bind(addr).await {
                Ok(l) => l,
                Err(e) => {
                    eprintln!("[MCP] Failed to bind to {}: {}", addr, e);
                    return;
                }
            };

            if let Err(e) = axum::serve(listener, app).await {
                eprintln!("[MCP] Server error: {}", e);
            }
        });
    });
}

async fn handle_sse(
    State(state): State<McpState>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let session_id = Uuid::new_v4().to_string();
    let (tx, rx) = mpsc::channel::<Result<Event, Infallible>>(32);

    {
        let mut sessions = state.sessions.write().await;
        sessions.insert(session_id.clone(), tx.clone());
    }

    // Send the initial endpoint event according to the MCP SSE Transport spec
    let endpoint_url = format!("/message?sessionId={}", session_id);
    let initial_event = Event::default().event("endpoint").data(endpoint_url);
    let _ = tx.send(Ok(initial_event)).await;

    let sessions_cleanup = state.sessions.clone();
    let cleanup_session_id = session_id.clone();

    tokio::spawn(async move {
        tx.closed().await;
        let mut sessions = sessions_cleanup.write().await;
        sessions.remove(&cleanup_session_id);
    });

    let stream = ReceiverStream::new(rx);
    Sse::new(stream).keep_alive(KeepAlive::default())
}

async fn handle_internal_content(
    State(state): State<McpState>,
    Query(query): Query<InternalContentQuery>,
    body: String,
) -> impl IntoResponse {
    if let Some(req_id) = query.req_id {
        let mut map = state.pending_contents.write().await;
        if let Some(sender) = map.remove(&req_id) {
            let _ = sender.send(body);
        }
    }
    StatusCode::OK
}

async fn handle_message(
    State(state): State<McpState>,
    Query(query): Query<MessageQuery>,
    Json(payload): Json<Value>,
) -> impl IntoResponse {
    let session_id = match query.session_id {
        Some(id) => id,
        None => {
            return (StatusCode::BAD_REQUEST, "Missing sessionId query parameter").into_response();
        }
    };

    let tx = {
        let sessions = state.sessions.read().await;
        match sessions.get(&session_id) {
            Some(sender) => sender.clone(),
            None => {
                return (StatusCode::NOT_FOUND, "Session not found").into_response();
            }
        }
    };

    let response = process_rpc_message(&state, payload).await;

    if let Some(resp) = response {
        let event = Event::default()
            .event("message")
            .data(resp.to_string());
        let _ = tx.send(Ok(event)).await;
    }

    StatusCode::ACCEPTED.into_response()
}

pub const MCP_HELP_TEXT: &str = "\
MCP Server (http://127.0.0.1:3567):
  GET  /mcp      Show this help text
  POST /mcp      Direct JSON-RPC endpoint (no SSE session required)
  GET  /events   SSE event stream (real-time push notifications)
  GET  /sse      SSE transport stream
  POST /message  SSE transport message endpoint (?sessionId=...)

Events (GET /events):
  window_opened  {\"profile\": \"...\", \"title\": \"...\", \"url\": \"...\"}
  window_closed  {\"profile\": \"...\"}
  title_changed  {\"profile\": \"...\", \"title\": \"...\"}

Examples:
  # Listen to real-time events:
  curl -N http://127.0.0.1:3567/events

  # List available tools:
  curl -X POST http://127.0.0.1:3567/mcp \\
    -H \"Content-Type: application/json\" \\
    -d '{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\",\"params\":{}}'

  # Call a tool (e.g. browser_open_tab):
  curl -X POST http://127.0.0.1:3567/mcp \\
    -H \"Content-Type: application/json\" \\
    -d '{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"browser_open_tab\",\"arguments\":{\"url\":\"https://example.com\"}}}'
";

static EVENT_TX: std::sync::OnceLock<tokio::sync::broadcast::Sender<(String, String)>> =
    std::sync::OnceLock::new();

fn event_sender() -> &'static tokio::sync::broadcast::Sender<(String, String)> {
    EVENT_TX.get_or_init(|| {
        let (tx, _) = tokio::sync::broadcast::channel(128);
        tx
    })
}

pub fn emit_event(event_type: &str, payload: Value) {
    let _ = event_sender().send((event_type.to_string(), payload.to_string()));
}

async fn handle_events() -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let mut rx_broadcast = event_sender().subscribe();
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Event, Infallible>>(64);

    tokio::spawn(async move {
        while let Ok((event_type, data)) = rx_broadcast.recv().await {
            let event = Event::default().event(event_type).data(data);
            if tx.send(Ok(event)).await.is_err() {
                break;
            }
        }
    });

    Sse::new(ReceiverStream::new(rx)).keep_alive(KeepAlive::default())
}

async fn handle_mcp_help() -> &'static str {
    MCP_HELP_TEXT
}

/// Direct HTTP JSON-RPC endpoint (no SSE session required).
async fn handle_mcp(
    State(state): State<McpState>,
    Json(payload): Json<Value>,
) -> impl IntoResponse {
    match process_rpc_message(&state, payload).await {
        Some(resp) => (StatusCode::OK, Json(resp)).into_response(),
        None => StatusCode::NO_CONTENT.into_response(),
    }
}

pub async fn process_rpc_message(state: &McpState, msg: Value) -> Option<Value> {
    let id = msg.get("id").cloned();
    let method = match msg.get("method").and_then(|m| m.as_str()) {
        Some(m) => m,
        None => return None,
    };

    let req_id = match id {
        Some(id_val) => id_val,
        None => return None, // Notifications require no response
    };

    match method {
        "initialize" => {
            Some(json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": {
                        "tools": {
                            "listChanged": false
                        }
                    },
                    "serverInfo": {
                        "name": "vector-browser",
                        "version": "0.1.0"
                    }
                }
            }))
        }
        "ping" => {
            Some(json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {}
            }))
        }
        "tools/list" => {
            Some(json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "tools": [
                        {
                            "name": "browser_open_tab",
                            "description": "Open a new browser tab with the specified URL",
                            "inputSchema": {
                                "type": "object",
                                "properties": {
                                    "url": { "type": "string", "description": "URL to navigate to" },
                                    "agent_id": { "type": "string", "description": "Agent identifier owning the tab" }
                                },
                                "required": ["url"]
                            }
                        },
                        {
                            "name": "browser_close_tab",
                            "description": "Close an existing browser tab",
                            "inputSchema": {
                                "type": "object",
                                "properties": {
                                    "tab_id": { "type": "string", "description": "Tab identifier to close" }
                                },
                                "required": ["tab_id"]
                            }
                        },
                        {
                            "name": "browser_get_page_content",
                            "description": "Get page semantic DOM tree or text content",
                            "inputSchema": {
                                "type": "object",
                                "properties": {
                                    "tab_id": { "type": "string", "description": "Tab identifier" },
                                    "mode": { "type": "string", "enum": ["semantic", "text"], "description": "Extraction mode" }
                                },
                                "required": ["tab_id"]
                            }
                        },
                        {
                            "name": "browser_interact",
                            "description": "Interact with a page element (click, type, scroll, hover)",
                            "inputSchema": {
                                "type": "object",
                                "properties": {
                                    "tab_id": { "type": "string", "description": "Tab identifier" },
                                    "action": { "type": "string", "enum": ["click", "type", "scroll", "hover"], "description": "Action type" },
                                    "target_ref": { "type": "string", "description": "Element reference ID (e.g. e12)" },
                                    "value": { "type": "string", "description": "Text value for typing or scroll direction" }
                                },
                                "required": ["tab_id", "action"]
                            }
                        },
                        {
                            "name": "browser_get_window_title",
                            "description": "Get the current title of a PWA window by profile name",
                            "inputSchema": {
                                "type": "object",
                                "properties": {
                                    "profile": { "type": "string", "description": "Profile name of the PWA window" }
                                },
                                "required": ["profile"]
                            }
                        },
                        {
                            "name": "list_open_windows",
                            "description": "List all open PWA windows with their profile name and title",
                            "inputSchema": {
                                "type": "object",
                                "properties": {}
                            }
                        },
                        {
                            "name": "list_open_tabs",
                            "description": "List all open browser tabs with their tab_id, url, and active status",
                            "inputSchema": {
                                "type": "object",
                                "properties": {}
                            }
                        }
                    ]
                }
            }))
        }
        "tools/call" => {
            let tool_name = msg.get("params")
                .and_then(|p| p.get("name"))
                .and_then(|n| n.as_str())
                .unwrap_or("");
            let arguments = msg.get("params").and_then(|p| p.get("arguments"));

            let result = handle_tool_call(state, tool_name, arguments).await;
            match result {
                Ok(text) => {
                    let res_val = if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&text) {
                        if parsed.get("content").is_some() {
                            parsed
                        } else {
                            json!({
                                "content": [{ "type": "text", "text": text }],
                                "isError": false
                            })
                        }
                    } else {
                        json!({
                            "content": [{ "type": "text", "text": text }],
                            "isError": false
                        })
                    };
                    Some(json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "result": res_val
                    }))
                }
                Err(err_msg) => Some(json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "result": {
                        "content": [{ "type": "text", "text": err_msg }],
                        "isError": true
                    }
                })),
            }
        }
        _ => {
            Some(json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "error": {
                    "code": -32601,
                    "message": format!("Method '{}' not found", method)
                }
            }))
        }
    }
}

async fn handle_tool_call(
    state: &McpState,
    tool_name: &str,
    arguments: Option<&Value>,
) -> Result<String, String> {
    let app = state.app_handle.as_ref().ok_or("Application handle not initialized")?;

    match tool_name {
        "browser_get_window_title" => {
            let args = arguments.ok_or("Missing arguments object")?;
            let profile = args
                .get("profile")
                .and_then(|p| p.as_str())
                .ok_or("Missing required parameter: profile")?
                .to_string();

            let (tx, rx) = std::sync::mpsc::channel();
            let app_clone = app.clone();
            let profile_clone = profile.clone();

            let res = app.run_on_main_thread(move || {
                let title = crate::pwa::get_window_title_by_profile(&app_clone, &profile_clone);
                let _ = tx.send(title);
            });

            if let Err(e) = res {
                return Err(format!("Failed to dispatch get_window_title to main thread: {}", e));
            }

            match rx.recv_timeout(std::time::Duration::from_secs(5)) {
                Ok(Some(title)) => Ok(title),
                Ok(None) => Err(format!("No open window found for profile: {}", profile)),
                Err(e) => Err(format!("Timed out waiting for window title: {}", e)),
            }
        }
        "list_open_windows" => {
            let (tx, rx) = std::sync::mpsc::channel();
            let app_clone = app.clone();

            let res = app.run_on_main_thread(move || {
                let windows: Vec<Value> = crate::pwa::list_open_windows(&app_clone)
                    .into_iter()
                    .map(|(profile, title, label)| json!({ "profile": profile, "title": title, "tab_id": label }))
                    .collect();
                let _ = tx.send(windows);
            });

            if let Err(e) = res {
                return Err(format!("Failed to dispatch list_open_windows to main thread: {}", e));
            }

            match rx.recv_timeout(std::time::Duration::from_secs(5)) {
                Ok(windows) => Ok(json!(windows).to_string()),
                Err(e) => Err(format!("Timed out waiting for open windows: {}", e)),
            }
        }
        "list_open_tabs" => {
            use tauri::Manager;
            let active_id = crate::tabs::get_active_tab_webview(app, None).map(|w| w.label().to_string());
            let tabs: Vec<Value> = app
                .webviews()
                .into_iter()
                .filter(|(k, _)| k.starts_with("tab-"))
                .map(|(k, wv)| {
                    let url = wv.url().map(|u| u.to_string()).unwrap_or_default();
                    let is_active = active_id.as_deref() == Some(k.as_str());
                    json!({
                        "tab_id": k,
                        "url": url,
                        "active": is_active
                    })
                })
                .collect();
            Ok(json!(tabs).to_string())
        }
        "browser_open_tab" => {
            let args = arguments.ok_or("Missing arguments object")?;
            let url = args.get("url").and_then(|u| u.as_str()).ok_or("Missing required parameter: url")?.to_string();
            let agent_id = args.get("agent_id").and_then(|a| a.as_str()).map(|s| s.to_string());

            let (tx, rx) = std::sync::mpsc::channel();
            let app_clone = app.clone();
            let url_clone = url.clone();

            let res = app.run_on_main_thread(move || {
                use tauri::{Emitter, Manager};
                if let Some(overlay) = app_clone.get_webview_window("overlay").or_else(|| app_clone.get_webview_window("main")) {
                    let _ = overlay.emit::<String>("open-url-in-new-tab", url_clone.clone());
                }

                let tab_res = crate::tabs::open_tab(app_clone.clone(), url_clone, None, None, None)
                    .map(|tab_id| {
                        let _ = crate::tabs::switch_tab(app_clone.clone(), tab_id.clone());
                        tab_id
                    });
                let _ = tx.send(tab_res);
            });

            if let Err(e) = res {
                return Err(format!("Failed to dispatch open_tab to main thread: {}", e));
            }

            match rx.recv_timeout(std::time::Duration::from_secs(15)) {
                Ok(Ok(tab_id)) => {
                    if let Some(agent) = agent_id {
                        Ok(format!("Opened tab {} for agent {} with URL: {}", tab_id, agent, url))
                    } else {
                        Ok(format!("Opened tab {} with URL: {}", tab_id, url))
                    }
                }
                Ok(Err(e)) => Err(format!("Failed to open tab: {}", e)),
                Err(e) => Err(format!("Timeout waiting for open_tab on main thread: {}", e)),
            }
        }
        "browser_close_tab" => {
            let args = arguments.ok_or("Missing arguments object")?;
            let tab_id = args.get("tab_id").and_then(|t| t.as_str()).ok_or("Missing required parameter: tab_id")?.to_string();

            let (tx, rx) = std::sync::mpsc::channel();
            let app_clone = app.clone();
            let tid = tab_id.clone();

            let res = app.run_on_main_thread(move || {
                let r = crate::tabs::close_tab(app_clone, tid);
                let _ = tx.send(r);
            });

            if let Err(e) = res {
                return Err(format!("Failed to dispatch close_tab to main thread: {}", e));
            }

            match rx.recv_timeout(std::time::Duration::from_secs(10)) {
                Ok(Ok(_)) => Ok(format!("Tab {} successfully closed", tab_id)),
                Ok(Err(e)) => Err(format!("Failed to close tab: {}", e)),
                Err(e) => Err(format!("Timeout waiting for close_tab on main thread: {}", e)),
            }
        }
        "browser_get_page_content" => {
            let args = arguments.ok_or("Missing arguments object")?;
            let tab_id = args.get("tab_id").and_then(|t| t.as_str()).ok_or("Missing required parameter: tab_id")?;
            let mode = args.get("mode").and_then(|m| m.as_str()).unwrap_or("semantic");

            let webview = crate::tabs::get_active_tab_webview(app, Some(tab_id))
                .ok_or_else(|| format!("Webview for tab '{}' not found", tab_id))?;

            let js_extract = format!(
                r#"
                (function() {{
                    try {{
                        let content = '';
                        if ("{mode}" === "text") {{
                            content = document.body ? document.body.innerText : '';
                        }} else {{
                            let idCounter = 1;
                            function buildTree(node) {{
                                if (!node) return '';
                                if (node.nodeType === Node.TEXT_NODE) {{
                                    let text = node.textContent.trim();
                                    return text ? text + ' ' : '';
                                }}
                                if (node.nodeType !== Node.ELEMENT_NODE) return '';

                                const tag = node.tagName.toLowerCase();
                                if (['script', 'style', 'noscript', 'svg'].includes(tag)) return '';

                                const isInteractive = ['a', 'button', 'input', 'select', 'textarea'].includes(tag) ||
                                                      node.getAttribute('role') === 'button' ||
                                                      node.onclick !== null;

                                let refAttr = '';
                                if (isInteractive) {{
                                    let refId = 'e' + (idCounter++);
                                    node.setAttribute('data-mcp-ref', refId);
                                    refAttr = ` ref="${{refId}}"`;
                                }}

                                let textVal = '';
                                for (let child of node.childNodes) {{
                                    textVal += buildTree(child);
                                }}
                                textVal = textVal.trim();

                                if (isInteractive || ['h1', 'h2', 'h3', 'p', 'form', 'main', 'header', 'nav', 'li', 'ul', 'section'].includes(tag)) {{
                                    let info = '';
                                    if (tag === 'a' && node.getAttribute('href')) {{
                                        info += ` href="${{node.getAttribute('href')}}"`;
                                    }}
                                    if (tag === 'input') {{
                                        info += ` type="${{node.getAttribute('type') || 'text'}}"`;
                                        if (node.value) info += ` value="${{node.value}}"`;
                                        if (node.placeholder) info += ` placeholder="${{node.placeholder}}"`;
                                    }}
                                    return `<${{tag}}${{refAttr}}${{info}}>${{textVal}}</${{tag}}>\n`;
                                }}
                                return textVal ? textVal + ' ' : '';
                            }}
                            content = buildTree(document.body);
                        }}
                        return content;
                    }} catch(err) {{
                        return 'Error: ' + err;
                    }}
                }})();
                "#,
                mode = mode
            );

            let page_url = webview.url().map(|u| u.to_string()).unwrap_or_else(|_| "unknown".to_string());
            let (tx, rx) = tokio::sync::oneshot::channel::<String>();
            let tx_cell = std::sync::Arc::new(std::sync::Mutex::new(Some(tx)));
            let script_str = js_extract;

            #[cfg(target_os = "linux")]
            {
                use webkit2gtk::WebViewExt;
                let tx_inner = tx_cell.clone();
                let _ = webview.with_webview(move |platform_webview| {
                    let inner = platform_webview.inner();
                    inner.evaluate_javascript(&script_str, None, None, None::<&webkit2gtk::gio::Cancellable>, move |res| {
                        let mut guard = tx_inner.lock().unwrap();
                        if let Some(sender) = guard.take() {
                            match res {
                                Ok(val) => {
                                    let _ = sender.send(val.to_string());
                                }
                                Err(e) => {
                                    let _ = sender.send(format!("Error extracting content: {}", e));
                                }
                            }
                        }
                    });
                });
            }

            match tokio::time::timeout(std::time::Duration::from_secs(5), rx).await {
                Ok(Ok(content)) => Ok(format!("Active tab URL: {}\n\n{}", page_url, content)),
                Ok(Err(_)) => Ok(format!("Active tab URL: {}. (Channel dropped)", page_url)),
                Err(_) => Ok(format!("Active tab URL: {}. (Timeout waiting for page content extraction)", page_url)),
            }
        }
        "browser_interact" => {
            let args = arguments.ok_or("Missing arguments object")?;
            let tab_id = args.get("tab_id").and_then(|t| t.as_str()).ok_or("Missing required parameter: tab_id")?;
            let action = args.get("action").and_then(|a| a.as_str()).unwrap_or("click");
            let target_ref = args.get("target_ref").and_then(|r| r.as_str()).unwrap_or("");
            let value = args.get("value").and_then(|v| v.as_str()).unwrap_or("");

            let webview = crate::tabs::get_active_tab_webview(app, Some(tab_id))
                .ok_or_else(|| format!("Webview for tab '{}' not found", tab_id))?;

            let val_lower = value.trim().to_lowercase();
            let scroll_delta: i32 = match val_lower.as_str() {
                "up" => -500,
                "down" => 500,
                "pageup" | "page_up" => -800,
                "pagedown" | "page_down" => 800,
                s => s.parse::<i32>().unwrap_or(500),
            };
            let is_scroll_top = val_lower == "top";
            let is_scroll_bottom = val_lower == "bottom";

            let js_action = match action {
                "click" => format!(
                    r#"
                    (function() {{
                        const target = "{0}".trim();
                        let el = null;
                        if (target !== "") {{
                            el = document.querySelector('[data-mcp-ref="' + target + '"]');
                            if (!el) {{
                                try {{ el = document.querySelector(target); }} catch(e) {{}}
                            }}
                            if (!el) {{
                                const tLower = target.toLowerCase();
                                const candidates = Array.from(document.querySelectorAll('a, button, input[type="button"], input[type="submit"], [role="button"], span, div, li, h1, h2, h3, h4, p'));
                                el = candidates.find(c => {{
                                    const text = (c.innerText || c.textContent || '').trim().toLowerCase();
                                    const aria = (c.getAttribute('aria-label') || '').trim().toLowerCase();
                                    const val = (c.value || '').trim().toLowerCase();
                                    return text === tLower || aria === tLower || val === tLower;
                                }});
                                if (!el) {{
                                    el = candidates.find(c => {{
                                        const text = (c.innerText || c.textContent || '').trim().toLowerCase();
                                        return text.includes(tLower) && text.length <= tLower.length + 30;
                                    }});
                                }}
                                if (!el) {{
                                    el = candidates.find(c => {{
                                        const href = (c.getAttribute('href') || '').toLowerCase();
                                        return href.length > 0 && href.includes(tLower);
                                    }});
                                }}
                            }}
                        }}
                        if (el) {{
                            const clickable = el.closest('a, button, [role="button"], input[type="button"], input[type="submit"]') || el;
                            clickable.scrollIntoView({{ behavior: 'auto', block: 'center' }});
                            clickable.focus();
                            const opts = {{ bubbles: true, cancelable: true, view: window }};
                            clickable.dispatchEvent(new MouseEvent('mousedown', opts));
                            clickable.dispatchEvent(new MouseEvent('mouseup', opts));
                            clickable.click();
                            if (clickable.tagName && clickable.tagName.toLowerCase() === 'a' && clickable.href && !clickable.href.startsWith('javascript:')) {{
                                window.location.href = clickable.href;
                            }}
                            return true;
                        }}
                        return false;
                    }})();
                    "#,
                    target_ref
                ),
                "hover" => format!(
                    r#"
                    (function() {{
                        let el = document.querySelector('[data-mcp-ref="{0}"]');
                        if (!el && "{0}" !== "") {{
                            try {{ el = document.querySelector("{0}"); }} catch(e) {{}}
                        }}
                        if (el) {{
                            el.scrollIntoView({{ behavior: 'auto', block: 'nearest' }});
                            const opts = {{ bubbles: true, cancelable: true, view: window }};
                            el.dispatchEvent(new MouseEvent('mouseover', opts));
                            el.dispatchEvent(new MouseEvent('mouseenter', opts));
                            return true;
                        }}
                        return false;
                    }})();
                    "#,
                    target_ref
                ),
                "type" => format!(
                    r#"
                    (function() {{
                        let el = document.querySelector('[data-mcp-ref="{0}"]');
                        if (!el && "{0}" !== "") {{
                            try {{ el = document.querySelector("{0}"); }} catch(e) {{}}
                        }}
                        if (el) {{
                            el.scrollIntoView({{ behavior: 'auto', block: 'nearest' }});
                            el.focus();
                            try {{
                                const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value')?.set
                                    || Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value')?.set;
                                if (setter) {{
                                    setter.call(el, {1:?});
                                }} else {{
                                    el.value = {1:?};
                                }}
                            }} catch(e) {{
                                el.value = {1:?};
                            }}
                            el.dispatchEvent(new Event('input', {{ bubbles: true }}));
                            el.dispatchEvent(new Event('change', {{ bubbles: true }}));
                            return true;
                        }}
                        return false;
                    }})();
                    "#,
                    target_ref, value
                ),
                "scroll" => format!(
                    r#"
                    (function() {{
                        if ("{0}" !== "") {{
                            let targetEl = document.querySelector('[data-mcp-ref="{0}"]');
                            if (!targetEl) {{
                                try {{ targetEl = document.querySelector("{0}"); }} catch(e) {{}}
                            }}
                            if (targetEl) {{
                                targetEl.scrollIntoView({{ behavior: 'smooth', block: 'center' }});
                                return true;
                            }}
                        }}

                        if ({1}) {{
                            window.scrollTo({{ top: 0, behavior: 'smooth' }});
                            if (document.scrollingElement) document.scrollingElement.scrollTop = 0;
                            document.documentElement.scrollTop = 0;
                            document.body.scrollTop = 0;
                            return true;
                        }}
                        if ({2}) {{
                            window.scrollTo({{ top: 999999, behavior: 'smooth' }});
                            if (document.scrollingElement) document.scrollingElement.scrollTop = 999999;
                            document.documentElement.scrollTop = 999999;
                            document.body.scrollTop = 999999;
                            return true;
                        }}

                        window.scrollBy({{ top: {3}, behavior: 'smooth' }});
                        if (document.scrollingElement) {{
                            document.scrollingElement.scrollTop += {3};
                        }}
                        document.documentElement.scrollTop += {3};
                        document.body.scrollTop += {3};

                        const allEls = document.querySelectorAll('main, div, section, article');
                        for (let i = 0; i < allEls.length; i++) {{
                            const c = allEls[i];
                            const s = window.getComputedStyle(c);
                            if ((s.overflowY === 'auto' || s.overflowY === 'scroll') && c.scrollHeight > c.clientHeight) {{
                                c.scrollTop += {3};
                            }}
                        }}
                        return true;
                    }})();
                    "#,
                    target_ref, is_scroll_top, is_scroll_bottom, scroll_delta
                ),
                _ => return Err(format!("Unsupported interaction action: {}", action)),
            };

            let _ = webview.eval(&js_action);
            Ok(format!("Executed action '{}' on target '{}' for tab {}", action, target_ref, tab_id))
        }
        "browser_take_screenshot" => {
            let args = arguments.ok_or("Missing arguments object")?;
            let tab_id = args.get("tab_id").and_then(|t| t.as_str()).ok_or("Missing required parameter: tab_id")?;

            let webview = crate::tabs::get_active_tab_webview(app, Some(tab_id))
                .ok_or_else(|| format!("Webview for tab '{}' not found", tab_id))?;
            let (tx, rx) = std::sync::mpsc::channel();
            
            #[cfg(target_os = "linux")]
            {
                use gtk::prelude::*;

                let tx_clone = tx.clone();
                let _ = webview.with_webview(move |platform_webview| {
                    let wv = platform_webview.inner();
                    let alloc = wv.allocation();
                    let width = alloc.width().max(1);
                    let height = alloc.height().max(1);

                    let surface = gdk::cairo::ImageSurface::create(gdk::cairo::Format::ARgb32, width, height);
                    match surface {
                        Ok(surface) => {
                            if let Ok(cr) = gdk::cairo::Context::new(&surface) {
                                wv.draw(&cr);
                                if let Some(pixbuf) = gdk::pixbuf_get_from_surface(&surface, 0, 0, width, height) {
                                    if let Ok(png_bytes) = pixbuf.save_to_bufferv("png", &[]) {
                                        let b64 = glib::base64_encode(&png_bytes);
                                        let _ = tx_clone.send(Ok(b64));
                                        return;
                                    }
                                }
                            }
                            let _ = tx_clone.send(Err("Failed to render webview surface".to_string()));
                        }
                        Err(e) => {
                            let _ = tx_clone.send(Err(format!("Failed to create surface: {}", e)));
                        }
                    }
                });
            }

            let base64_data = rx.recv_timeout(std::time::Duration::from_secs(4))
                .map_err(|_| "Screenshot capture timed out".to_string())?
                .map_err(|e| e)?;

            let clean_base64 = base64_data.trim_matches('"').to_string();

            if clean_base64.is_empty() {
                return Err("Failed to generate image screenshot from webview".to_string());
            }

            let result_json = serde_json::json!({
                "content": [
                    {
                        "type": "image",
                        "data": clean_base64,
                        "mimeType": "image/png"
                    }
                ],
                "isError": false
            });

            Ok(result_json.to_string())
        }
        _ => Err(format!("Unknown tool: {}", tool_name)),
    }
}

async fn ensure_browser_running() -> Result<(), String> {
    if tokio::net::TcpStream::connect("127.0.0.1:3567").await.is_ok() {
        return Ok(());
    }

    let exe = std::env::current_exe().map_err(|e| format!("Failed to locate yab binary: {}", e))?;
    std::process::Command::new(exe)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("Failed to launch yab: {}", e))?;

    for _ in 0..75 {
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        if tokio::net::TcpStream::connect("127.0.0.1:3567").await.is_ok() {
            return Ok(());
        }
    }

    Err("Timed out waiting for yab MCP server on 127.0.0.1:3567".to_string())
}

pub async fn run_stdio_loop() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let dummy_state = McpState {
        app_handle: None,
        sessions: Arc::new(tokio::sync::RwLock::new(HashMap::new())),
        pending_contents: Arc::new(tokio::sync::RwLock::new(HashMap::new())),
    };

    let client = reqwest::Client::new();
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut stdout = tokio::io::stdout();

    while let Ok(Some(line)) = lines.next_line().await {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let msg: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(_) => continue,
        };

        let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");
        let has_id = msg.get("id").is_some();

        let response = if !has_id || matches!(method, "initialize" | "ping" | "tools/list") {
            process_rpc_message(&dummy_state, msg.clone()).await
        } else {
            let req_id = msg.get("id").cloned().unwrap_or(Value::Null);
            match ensure_browser_running().await {
                Ok(()) => match client
                    .post("http://127.0.0.1:3567/message")
                    .json(&msg)
                    .send()
                    .await
                {
                    Ok(resp) => resp.json::<Value>().await.ok(),
                    Err(e) => Some(json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "error": { "code": -32000, "message": format!("Failed to reach yab MCP: {}", e) }
                    })),
                },
                Err(e) => Some(json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "error": { "code": -32000, "message": e }
                })),
            }
        };

        if let Some(resp) = response {
            if let Ok(out) = serde_json::to_string(&resp) {
                let _ = stdout.write_all(out.as_bytes()).await;
                let _ = stdout.write_all(b"\n").await;
                let _ = stdout.flush().await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_rpc_initialize_and_tools_list() {
        let state = McpState {
            app_handle: None,
            sessions: Arc::new(RwLock::new(HashMap::new())),
        };

        // 1. Test initialize method
        let init_req = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": { "name": "test-client", "version": "1.0.0" }
            }
        });

        let init_resp = process_rpc_message(&state, init_req).await.expect("Expected response");
        assert_eq!(init_resp["id"], 1);
        assert_eq!(init_resp["result"]["serverInfo"]["name"], "vector-browser");
        assert_eq!(init_resp["result"]["protocolVersion"], "2024-11-05");

        // 2. Test tools/list method
        let tools_req = json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/list",
            "params": {}
        });

        let tools_resp = process_rpc_message(&state, tools_req).await.expect("Expected response");
        assert_eq!(tools_resp["id"], 2);
        let tools = tools_resp["result"]["tools"].as_array().expect("Tools must be an array");
        assert!(tools.iter().any(|t| t["name"] == "browser_open_tab"));
        assert!(tools.iter().any(|t| t["name"] == "browser_get_page_content"));
        assert!(tools.iter().any(|t| t["name"] == "browser_interact"));
    }
}