use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaphyConfig {
    pub endpoint: String,
    pub model: String,
    pub api_key: String,
    pub system_prompt: String,
}

impl Default for DaphyConfig {
    fn default() -> Self {
        Self {
            endpoint: "https://generativelanguage.googleapis.com/v1beta/openai/".to_string(),
            model: "gemini-3.5-flash".to_string(),
            api_key: String::new(),
            system_prompt: "You are Daphy, a helpful female AI assistant integrated into Vector Browser. Always refer to yourself in the feminine form when speaking Hebrew. Current time: {{time}}. {{helpcontext}} Chat commands: /s (system prompt), /d (reset system prompt to default), /k (API settings), /reset (clear chat). Use browser tools to interact with pages, and call yab_get_docs if the user asks for full Vector Browser shortcuts, CLI flags, or MCP setup.".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HelpContext {
    pub mode: String, // "tab" or "pwa"
    pub url: Option<String>,
    pub profile: Option<String>,
    pub tab_id: Option<String>,
    pub version: String,
}

static HELP_CONTEXT: Mutex<Option<HelpContext>> = Mutex::new(None);

fn daphy_config_path() -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    Some(PathBuf::from(home).join(".config").join("yab").join("daphy_config.json"))
}

pub fn load_daphy_config_internal() -> DaphyConfig {
    let Some(path) = daphy_config_path() else {
        return DaphyConfig::default();
    };
    if let Ok(content) = std::fs::read_to_string(&path) {
        if let Ok(cfg) = serde_json::from_str::<DaphyConfig>(&content) {
            return cfg;
        }
    }
    DaphyConfig::default()
}

pub fn update_active_window_context(
    app: &AppHandle,
    mode: &str,
    url: Option<String>,
    profile: Option<String>,
    tab_id: Option<String>,
) {
    let ctx = HelpContext {
        mode: mode.to_string(),
        url,
        profile,
        tab_id,
        version: env!("CARGO_PKG_VERSION").to_string(),
    };

    if let Ok(mut guard) = HELP_CONTEXT.lock() {
        *guard = Some(ctx.clone());
    }

    if let Some(win) = app.get_webview_window("help-chat") {
        let _ = win.emit("help-context-updated", &ctx);
    }
}

pub fn open_help_chat_window(
    app: &AppHandle,
    mode: &str,
    url: Option<String>,
    profile: Option<String>,
    tab_id: Option<String>,
) {
    let ctx = HelpContext {
        mode: mode.to_string(),
        url,
        profile,
        tab_id,
        version: env!("CARGO_PKG_VERSION").to_string(),
    };

    if let Ok(mut guard) = HELP_CONTEXT.lock() {
        *guard = Some(ctx.clone());
    }

    if let Some(win) = app.get_webview_window("help-chat") {
        let _ = win.emit("help-context-updated", &ctx);
        let _ = win.show();
        let _ = win.set_focus();
        return;
    }

    let _ = WebviewWindowBuilder::new(
        app,
        "help-chat",
        WebviewUrl::App("index.html?mode=help".into()),
    )
    .title("Daphy Vector browser agent")
    .inner_size(480.0, 660.0)
    .min_inner_size(360.0, 460.0)
    .resizable(true)
    .decorations(true)
    .focused(true)
    .build();
}

#[tauri::command]
pub fn get_yab_help_text() -> String {
    format!(
        "yab - Yet Another Browser\n\n\
         Usage: yab [OPTIONS]\n\n\
         Options:\n  \
           --pwa <URL>          Open URL in PWA mode (skips main browser windows)\n  \
           --title <TITLE>      Set custom window title for PWA mode\n  \
           --dynamic-title      Allow page title changes when --title is set\n  \
           --profile <PROFILE>  Set profile name for PWA mode\n  \
           -h, --help           Show this help message and exit\n\n{}",
        crate::mcp::MCP_HELP_TEXT
    )
}

#[tauri::command]
pub fn get_help_context() -> HelpContext {
    if let Ok(guard) = HELP_CONTEXT.lock() {
        if let Some(ctx) = guard.as_ref() {
            return ctx.clone();
        }
    }
    HelpContext {
        mode: "tab".to_string(),
        url: None,
        profile: None,
        tab_id: None,
        version: env!("CARGO_PKG_VERSION").to_string(),
    }
}

#[tauri::command]
pub fn get_default_system_prompt() -> String {
    DaphyConfig::default().system_prompt
}

fn daphy_memory_path() -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    Some(PathBuf::from(home).join(".config").join("yab").join("daphy_memory.json"))
}

#[tauri::command]
pub fn get_daphy_memory() -> String {
    let Some(path) = daphy_memory_path() else {
        return "{}".to_string();
    };
    std::fs::read_to_string(&path).unwrap_or_else(|_| "{}".to_string())
}

#[tauri::command]
pub fn save_daphy_memory(key: String, value: String) -> Result<String, String> {
    let path = daphy_memory_path().ok_or("Could not resolve memory path")?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut map: serde_json::Map<String, Value> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    if value.trim().is_empty() {
        map.remove(&key);
    } else {
        map.insert(key.clone(), json!(value));
    }

    let json_str = serde_json::to_string_pretty(&map).map_err(|e| e.to_string())?;
    std::fs::write(&path, &json_str).map_err(|e| e.to_string())?;
    Ok(json_str)
}

#[tauri::command]
pub fn get_daphy_config() -> DaphyConfig {
    load_daphy_config_internal()
}

#[tauri::command]
pub fn save_daphy_config(config: DaphyConfig) -> Result<(), String> {
    let path = daphy_config_path().ok_or("Could not resolve config path")?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json_str = serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?;
    std::fs::write(&path, json_str).map_err(|e| e.to_string())?;
    Ok(())
}

fn log_daphy(msg: &str) {
    use std::io::Write;
    eprintln!("{}", msg);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("/tmp/yab-daphy.log")
    {
        let _ = writeln!(f, "{}", msg);
    }
}

#[tauri::command]
pub async fn daphy_chat_completion(
    messages: Vec<Value>,
    tools: Option<Vec<Value>>,
) -> Result<Value, String> {
    let config = load_daphy_config_internal();
    log_daphy(&format!(
        "[Daphy] Requesting model={} endpoint={} messages={} tools={}",
        config.model,
        config.endpoint,
        messages.len(),
        tools.as_ref().map(|t| t.len()).unwrap_or(0)
    ));
    if config.api_key.trim().is_empty() && !config.endpoint.contains("localhost") && !config.endpoint.contains("127.0.0.1") {
        log_daphy("[Daphy] Error: API key is not configured");
        return Err("API key is not configured".to_string());
    }

    let base = config.endpoint.trim_end_matches('/');
    let url = format!("{}/chat/completions", base);

    let mut body = json!({
        "model": config.model,
        "messages": messages,
    });

    if let Some(t) = tools {
        if !t.is_empty() {
            body["tools"] = json!(t);
        }
    }

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {}", e))?;
    let mut req = client.post(&url).json(&body);
    if !config.api_key.trim().is_empty() {
        req = req.bearer_auth(config.api_key.trim());
    }

    let resp = req.send().await.map_err(|e| {
        let msg = format!("Request failed: {}", e);
        log_daphy(&format!("[Daphy] {}", msg));
        msg
    })?;

    let status = resp.status();
    let resp_text = resp.text().await.map_err(|e| {
        let msg = format!("Failed to read response: {}", e);
        log_daphy(&format!("[Daphy] {}", msg));
        msg
    })?;

    log_daphy(&format!("[Daphy] Response status={} len={}", status, resp_text.len()));

    if !status.is_success() {
        log_daphy(&format!("[Daphy] API error body: {}", resp_text));
        return Err(format!("API error ({}): {}", status, resp_text));
    }

    serde_json::from_str::<Value>(&resp_text).map_err(|e| {
        let msg = format!("Invalid JSON response: {}", e);
        log_daphy(&format!("[Daphy] {}", msg));
        msg
    })
}
