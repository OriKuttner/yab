use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, Notify};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VectorClientConfig {
    pub enabled: bool,
    pub server_url: String,
    pub api_key: String,
    pub allowed_base: String,
    pub blacklisted_paths: Vec<String>,
    pub sound_enabled: bool,
}

impl Default for VectorClientConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            server_url: "https://myassistant.heliconbooks.com".to_string(),
            api_key: "office_manager_secure_key_2026".to_string(),
            allowed_base: "~".to_string(),
            blacklisted_paths: vec![
                "~/.ssh".to_string(),
                "~/.gnupg".to_string(),
                "~/.aws".to_string(),
                "~/.bashrc".to_string(),
                "~/.profile".to_string(),
                "~/.bash_profile".to_string(),
                "~/.zshrc".to_string(),
            ],
            sound_enabled: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VectorClientStatus {
    pub connected: bool,
    pub server_url: String,
    pub last_error: Option<String>,
}

pub struct VectorClientState {
    pub config: Mutex<VectorClientConfig>,
    pub connected: Mutex<bool>,
    pub last_error: Mutex<Option<String>>,
    pub restart_notify: Notify,
}

impl VectorClientState {
    pub fn new() -> Arc<Self> {
        let config = load_config();
        Arc::new(Self {
            config: Mutex::new(config),
            connected: Mutex::new(false),
            last_error: Mutex::new(None),
            restart_notify: Notify::new(),
        })
    }
}

fn config_file_path() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    PathBuf::from(home).join(".config").join("yab").join("vector_client.json")
}

fn load_config() -> VectorClientConfig {
    let path = config_file_path();
    if let Ok(content) = std::fs::read_to_string(&path) {
        if let Ok(cfg) = serde_json::from_str::<VectorClientConfig>(&content) {
            return cfg;
        }
    }
    VectorClientConfig::default()
}

fn save_config_to_disk(cfg: &VectorClientConfig) -> Result<(), String> {
    let path = config_file_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json_str = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    std::fs::write(&path, json_str).map_err(|e| e.to_string())
}

fn expand_path(p: &str) -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    if p == "~" {
        PathBuf::from(home)
    } else if let Some(rest) = p.strip_prefix("~/") {
        PathBuf::from(home).join(rest)
    } else {
        PathBuf::from(p)
    }
}

fn is_path_allowed(target: &str, cfg: &VectorClientConfig) -> Result<PathBuf, String> {
    let expanded = expand_path(target);
    let abs_target = if expanded.is_absolute() {
        expanded
    } else {
        expand_path(&cfg.allowed_base).join(expanded)
    };

    // Normalize without requiring the file to exist yet
    let normalized = abs_target.canonicalize().unwrap_or_else(|_| abs_target.clone());
    let base = expand_path(&cfg.allowed_base);
    let norm_base = base.canonicalize().unwrap_or(base);

    if !normalized.starts_with(&norm_base) {
        return Err(format!(
            "Path {:?} is outside allowed_base {:?}",
            normalized, norm_base
        ));
    }

    for bl in &cfg.blacklisted_paths {
        let bl_path = expand_path(bl);
        let norm_bl = bl_path.canonicalize().unwrap_or(bl_path);
        if normalized.starts_with(&norm_bl) {
            return Err(format!("Path {:?} is blacklisted", normalized));
        }
    }

    Ok(abs_target)
}

fn is_command_safe(cmd: &str) -> Result<(), String> {
    let lower = cmd.to_lowercase();
    let dangerous = [
        "rm -rf /",
        "rm -rf /*",
        "mkfs",
        "dd if=",
        ":(){:|:&};:",
        "> /dev/sda",
        "chmod -r 777 /",
    ];
    for pattern in dangerous {
        if lower.contains(pattern) {
            return Err(format!("Command blocked for safety: matches '{}'", pattern));
        }
    }
    Ok(())
}

/// Play a short non-blocking notification sound on Linux for Vector updates.
pub fn play_update_sound() {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static LAST_NOTIFY_MS: AtomicU64 = AtomicU64::new(0);
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let prev = LAST_NOTIFY_MS.load(Ordering::Relaxed);
    if now_ms.saturating_sub(prev) < 3000 {
        return;
    }
    if LAST_NOTIFY_MS
        .compare_exchange(prev, now_ms, Ordering::Relaxed, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
}

pub fn start_vector_client(state: Arc<VectorClientState>) {
    tauri::async_runtime::spawn(async move {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        let mut backoff_secs = 3u64;

        loop {
            let cfg = state.config.lock().await.clone();
            if !cfg.enabled || cfg.server_url.trim().is_empty() {
                *state.connected.lock().await = false;
                state.restart_notify.notified().await;
                backoff_secs = 3;
                continue;
            }

            let sse_url = format!("{}/events?client=desktop", cfg.server_url.trim_end_matches('/'));
            println!("[VectorClient] Connecting to SSE stream at {}", sse_url);

            let req = client
                .get(&sse_url)
                .header("x-api-key", &cfg.api_key)
                .header("Accept", "text/event-stream");

            tokio::select! {
                _ = state.restart_notify.notified() => {
                    *state.connected.lock().await = false;
                    backoff_secs = 3;
                    continue;
                }
                res = req.send() => {
                    match res {
                        Ok(resp) if resp.status().is_success() => {
                            *state.connected.lock().await = true;
                            *state.last_error.lock().await = None;
                            backoff_secs = 3;
                            println!("[VectorClient] Connected to Vector SSE stream.");

                            let mut stream = resp.bytes_stream();
                            let mut buffer = String::new();

                            loop {
                                tokio::select! {
                                    _ = state.restart_notify.notified() => {
                                        break;
                                    }
                                    chunk = stream.next() => {
                                        match chunk {
                                            Some(Ok(bytes)) => {
                                                buffer.push_str(&String::from_utf8_lossy(&bytes));
                                                while let Some(idx) = buffer.find("\n\n") {
                                                    let raw_msg = buffer[..idx].trim().to_string();
                                                    buffer.drain(..idx + 2);
                                                    for line in raw_msg.lines() {
                                                        if let Some(data_str) = line.strip_prefix("data:") {
                                                            let data_str = data_str.trim();
                                                            if let Ok(payload) = serde_json::from_str::<Value>(data_str) {
                                                                handle_sse_payload(
                                                                    payload,
                                                                    &cfg,
                                                                    &client,
                                                                );
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                            Some(Err(e)) => {
                                                *state.last_error.lock().await = Some(e.to_string());
                                                break;
                                            }
                                            None => {
                                                *state.last_error.lock().await = Some("SSE stream ended".to_string());
                                                break;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        Ok(resp) => {
                            let err_msg = format!("HTTP {}", resp.status());
                            *state.last_error.lock().await = Some(err_msg);
                        }
                        Err(e) => {
                            *state.last_error.lock().await = Some(e.to_string());
                        }
                    }
                }
            }

            *state.connected.lock().await = false;
            tokio::select! {
                _ = state.restart_notify.notified() => {
                    backoff_secs = 3;
                }
                _ = tokio::time::sleep(Duration::from_secs(backoff_secs)) => {
                    backoff_secs = (backoff_secs * 2).min(30);
                }
            }
        }
    });
}

fn handle_sse_payload(payload: Value, cfg: &VectorClientConfig, client: &reqwest::Client) {
    let msg_type = payload.get("type").and_then(|v| v.as_str()).unwrap_or("");
    match msg_type {
        "tool_call" => {
            if cfg.sound_enabled {
                play_update_sound();
            }
            let cfg_clone = cfg.clone();
            let client_clone = client.clone();
            tokio::spawn(async move {
                let response = execute_desktop_tool_call(&payload, &cfg_clone).await;
                send_response(&client_clone, &cfg_clone, response).await;
            });
        }
        "command" => {
            if cfg.sound_enabled {
                play_update_sound();
            }
            if let Some(cmd_data) = payload.get("data").cloned() {
                let cfg_clone = cfg.clone();
                let client_clone = client.clone();
                tokio::spawn(async move {
                    let response = execute_legacy_command(&cmd_data, &cfg_clone).await;
                    send_response(&client_clone, &cfg_clone, response).await;
                });
            }
        }
        "agent_thinking" => {
            if cfg.sound_enabled {
                play_update_sound();
            }
        }
        "ping" => {}
        _ => {}
    }
}

async fn send_response(client: &reqwest::Client, cfg: &VectorClientConfig, payload: Value) {
    let url = format!("{}/response", cfg.server_url.trim_end_matches('/'));
    if let Err(e) = client
        .post(&url)
        .header("x-api-key", &cfg.api_key)
        .json(&payload)
        .send()
        .await
    {
        eprintln!("[VectorClient] Failed to send response to {}: {}", url, e);
    }
}

async fn execute_legacy_command(cmd_data: &Value, cfg: &VectorClientConfig) -> Value {
    let action = cmd_data.get("action").and_then(|v| v.as_str()).unwrap_or("");
    match action {
        "read_dir" => {
            let target = cmd_data.get("path").and_then(|v| v.as_str()).unwrap_or(".");
            match is_path_allowed(target, cfg) {
                Ok(path) => match std::fs::read_dir(&path) {
                    Ok(entries) => {
                        let files: Vec<String> = entries
                            .filter_map(|e| e.ok())
                            .map(|e| e.file_name().to_string_lossy().to_string())
                            .collect();
                        json!({
                            "type": "response",
                            "recipient": "phone",
                            "action": "read_dir",
                            "success": true,
                            "data": files
                        })
                    }
                    Err(e) => json!({
                        "type": "response",
                        "recipient": "phone",
                        "action": "read_dir",
                        "success": false,
                        "data": e.to_string()
                    }),
                },
                Err(e) => json!({
                    "type": "response",
                    "recipient": "phone",
                    "action": "read_dir",
                    "success": false,
                    "data": e
                }),
            }
        }
        "run_cmd" => {
            let cmd = cmd_data.get("command").and_then(|v| v.as_str()).unwrap_or("");
            if let Err(e) = is_command_safe(cmd) {
                return json!({
                    "type": "response",
                    "recipient": "phone",
                    "action": "run_cmd",
                    "success": false,
                    "stdout": "",
                    "stderr": e
                });
            }
            match tokio::process::Command::new("sh").arg("-c").arg(cmd).output().await {
                Ok(out) => json!({
                    "type": "response",
                    "recipient": "phone",
                    "action": "run_cmd",
                    "success": out.status.success(),
                    "stdout": String::from_utf8_lossy(&out.stdout).to_string(),
                    "stderr": String::from_utf8_lossy(&out.stderr).to_string()
                }),
                Err(e) => json!({
                    "type": "response",
                    "recipient": "phone",
                    "action": "run_cmd",
                    "success": false,
                    "stdout": "",
                    "stderr": e.to_string()
                }),
            }
        }
        _ => json!({
            "type": "response",
            "recipient": "phone",
            "action": action,
            "success": false,
            "data": format!("Unknown action: {}", action)
        }),
    }
}

async fn execute_mcp_sse_rpc(url: &str, method: &str, params: Value, timeout_ms: u64) -> Result<Value, String> {
    use futures_util::StreamExt;

    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(timeout_ms))
        .build()
        .map_err(|e| e.to_string())?;

    let sse_resp = client.get(url).send().await.map_err(|e| format!("MCP SSE connect failed: {}", e))?;
    if !sse_resp.status().is_success() {
        return Err(format!("MCP SSE HTTP {}", sse_resp.status()));
    }

    let mut stream = sse_resp.bytes_stream();
    let mut buffer = String::new();
    let mut post_url: Option<String> = None;

    let base_origin = if let Some(idx) = url.find("://") {
        let rest = &url[idx + 3..];
        if let Some(slash) = rest.find('/') {
            &url[..idx + 3 + slash]
        } else {
            url
        }
    } else {
        url
    };

    let deadline = tokio::time::Instant::now() + Duration::from_millis(timeout_ms);

    // 1. Read SSE until we get the `endpoint` event
    while post_url.is_none() {
        let chunk_res = tokio::time::timeout_at(deadline, stream.next())
            .await
            .map_err(|_| "MCP SSE timeout waiting for endpoint".to_string())?;
        let Some(chunk) = chunk_res else {
            return Err("MCP SSE stream closed before endpoint".to_string());
        };
        let bytes = chunk.map_err(|e| format!("MCP SSE read error: {}", e))?;
        buffer.push_str(&String::from_utf8_lossy(&bytes));

        while let Some(pos) = buffer.find("\n\n") {
            let event_block = buffer[..pos].to_string();
            buffer = buffer[pos + 2..].to_string();
            let mut is_endpoint = false;
            let mut data_line = String::new();
            for line in event_block.lines() {
                let line = line.trim_end_matches('\r');
                if line == "event: endpoint" {
                    is_endpoint = true;
                } else if let Some(d) = line.strip_prefix("data:") {
                    data_line = d.trim().to_string();
                }
            }
            if is_endpoint && !data_line.is_empty() {
                let resolved = if data_line.starts_with("http://") || data_line.starts_with("https://") {
                    data_line
                } else if data_line.starts_with('/') {
                    format!("{}{}", base_origin, data_line)
                } else {
                    format!("{}/{}", base_origin, data_line)
                };
                post_url = Some(resolved);
                break;
            }
        }
    }

    let post_url = post_url.unwrap();
    let rpc_body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": method,
        "params": params
    });

    let post_resp = client
        .post(&post_url)
        .json(&rpc_body)
        .send()
        .await
        .map_err(|e| format!("MCP RPC POST failed: {}", e))?;

    let status = post_resp.status();
    let post_text = post_resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!("MCP RPC HTTP {}: {}", status, post_text));
    }
    if !post_text.trim().is_empty() {
        if let Ok(json_resp) = serde_json::from_str::<Value>(&post_text) {
            if json_resp.get("result").is_some() || json_resp.get("error").is_some() {
                if let Some(err) = json_resp.get("error") {
                    return Err(format!("MCP RPC error: {}", err));
                }
                return Ok(json_resp.get("result").cloned().unwrap_or(Value::Null));
            }
        }
    }

    // 2. Wait for the JSON-RPC response on the SSE stream
    loop {
        while let Some(pos) = buffer.find("\n\n") {
            let event_block = buffer[..pos].to_string();
            buffer = buffer[pos + 2..].to_string();
            for line in event_block.lines() {
                let line = line.trim_end_matches('\r');
                if let Some(d) = line.strip_prefix("data:") {
                    let data_str = d.trim();
                    if let Ok(json_resp) = serde_json::from_str::<Value>(data_str) {
                        if json_resp.get("id").and_then(|v| v.as_i64()) == Some(1) {
                            if let Some(err) = json_resp.get("error") {
                                return Err(format!("MCP RPC error: {}", err));
                            }
                            return Ok(json_resp.get("result").cloned().unwrap_or(Value::Null));
                        }
                    }
                }
            }
        }

        let chunk_res = tokio::time::timeout_at(deadline, stream.next())
            .await
            .map_err(|_| "MCP SSE timeout waiting for RPC response".to_string())?;
        let Some(chunk) = chunk_res else {
            return Err("MCP SSE stream closed before RPC response".to_string());
        };
        let bytes = chunk.map_err(|e| format!("MCP SSE read error: {}", e))?;
        buffer.push_str(&String::from_utf8_lossy(&bytes));
    }
}

async fn execute_desktop_tool_call(tool_call: &Value, cfg: &VectorClientConfig) -> Value {
    let request_id = tool_call
        .get("request_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let raw_name = tool_call
        .get("tool")
        .or_else(|| tool_call.get("name"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let raw_args = tool_call
        .get("args")
        .or_else(|| tool_call.get("arguments"))
        .or_else(|| tool_call.get("params"))
        .or_else(|| tool_call.get("parameters"))
        .or_else(|| tool_call.get("input"))
        .cloned()
        .unwrap_or_else(|| tool_call.clone());
    let args = match raw_args {
        Value::String(ref s) => serde_json::from_str::<Value>(s).unwrap_or_else(|_| json!({})),
        other => other,
    };

    let tool_name = match raw_name {
        "view_file" | "read" => "read_file",
        "ls" | "dir_list" | "read_dir" | "list_dir" => "list_directory",
        "grep" | "search_files" | "search_in_files" => "grep_search",
        "find" | "glob_search" | "file_search" => "find_files",
        "replace_file_content" => "patch_file",
        "run_write_command" => "run_command",
        other => other,
    };

    let result: Result<Value, String> = match tool_name {
        "list_directory" => {
            let target = args.get("path").and_then(|v| v.as_str()).unwrap_or(".");
            is_path_allowed(target, cfg).and_then(|path| {
                let entries = std::fs::read_dir(&path).map_err(|e| e.to_string())?;
                let mut items = Vec::new();
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
                    items.push(json!({ "name": name, "is_dir": is_dir }));
                }
                Ok(json!({ "files": items }))
            })
        }
        "read_file" => {
            let target = args
                .get("path")
                .or_else(|| args.get("file_path"))
                .or_else(|| args.get("AbsolutePath"))
                .or_else(|| args.get("target_file"))
                .or_else(|| args.get("file"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if target.trim().is_empty() {
                Err("Missing required 'path' parameter".to_string())
            } else {
                is_path_allowed(target, cfg).and_then(|path| {
                    let content = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
                    let start = args.get("start_line").and_then(|v| v.as_u64()).map(|n| n.saturating_sub(1) as usize);
                    let end = args.get("end_line").and_then(|v| v.as_u64()).map(|n| n as usize);
                    let sliced = match (start, end) {
                        (Some(s), Some(e)) => content
                            .lines()
                            .skip(s)
                            .take(e.saturating_sub(s))
                            .collect::<Vec<_>>()
                            .join("\n"),
                        (Some(s), None) => content.lines().skip(s).collect::<Vec<_>>().join("\n"),
                        _ => content,
                    };
                    Ok(json!({ "content": sliced }))
                })
            }
        }
        "write_file" => {
            let target = args
                .get("path")
                .or_else(|| args.get("file_path"))
                .or_else(|| args.get("filepath"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let content = args
                .get("content")
                .or_else(|| args.get("change"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let start_line = args
                .get("startLine")
                .or_else(|| args.get("start_line"))
                .and_then(|v| v.as_u64())
                .map(|v| v as usize);
            let end_line = args
                .get("endLine")
                .or_else(|| args.get("end_line"))
                .and_then(|v| v.as_u64())
                .map(|v| v as usize);
            is_path_allowed(target, cfg).and_then(|path| {
                if path.exists() {
                    backup_file(&path);
                }
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                let final_content = match (path.exists(), start_line, end_line) {
                    (true, Some(s), Some(e)) if s > 0 && e >= s => {
                        let existing = std::fs::read_to_string(&path).map_err(|err| err.to_string())?;
                        let mut lines: Vec<&str> = existing.lines().collect();
                        let start_idx = (s - 1).min(lines.len());
                        let end_idx = e.min(lines.len());
                        let replacement_lines: Vec<&str> = content.lines().collect();
                        lines.splice(start_idx..end_idx, replacement_lines);
                        let mut joined = lines.join("\n");
                        if existing.ends_with('\n') || content.ends_with('\n') {
                            joined.push('\n');
                        }
                        joined
                    }
                    _ => content.to_string(),
                };
                std::fs::write(&path, final_content).map_err(|e| e.to_string())?;
                Ok(json!({ "written": true, "path": path.to_string_lossy() }))
            })
        }
        "patch_file" => {
            let target = args
                .get("path")
                .or_else(|| args.get("file_path"))
                .or_else(|| args.get("filepath"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let find_str = args
                .get("target")
                .or_else(|| args.get("old_str"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let replace_str = args
                .get("replacement")
                .or_else(|| args.get("new_str"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            is_path_allowed(target, cfg).and_then(|path| {
                let existing = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
                if !existing.contains(find_str) {
                    return Err("Target content not found in file".to_string());
                }
                backup_file(&path);
                let updated = existing.replacen(find_str, replace_str, 1);
                std::fs::write(&path, updated).map_err(|e| e.to_string())?;
                Ok(json!({ "patched": true }))
            })
        }
        "grep_search" => {
            let query = args
                .get("query")
                .or_else(|| args.get("pattern"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let target = args.get("path").and_then(|v| v.as_str()).unwrap_or(".");
            match is_path_allowed(target, cfg) {
                Ok(path) => {
                    match tokio::process::Command::new("grep")
                        .args(["-rn", "--max-count=100", query])
                        .arg(&path)
                        .output()
                        .await
                    {
                        Ok(out) => Ok(json!({
                            "matches": String::from_utf8_lossy(&out.stdout).to_string()
                        })),
                        Err(e) => Err(e.to_string()),
                    }
                }
                Err(e) => Err(e),
            }
        }
        "find_files" => {
            let pattern = args
                .get("pattern")
                .or_else(|| args.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or("*");
            let target = args.get("path").and_then(|v| v.as_str()).unwrap_or(".");
            match is_path_allowed(target, cfg) {
                Ok(path) => {
                    match tokio::process::Command::new("find")
                        .arg(&path)
                        .args(["-maxdepth", "5", "-name", pattern])
                        .output()
                        .await
                    {
                        Ok(out) => {
                            let files: Vec<String> = String::from_utf8_lossy(&out.stdout)
                                .lines()
                                .map(|s| s.to_string())
                                .collect();
                            Ok(json!({ "files": files }))
                        }
                        Err(e) => Err(e.to_string()),
                    }
                }
                Err(e) => Err(e),
            }
        }
        "run_command" => {
            let cmd = args
                .get("command")
                .or_else(|| args.get("CommandLine"))
                .or_else(|| args.get("cmd"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let cwd = args
                .get("cwd")
                .or_else(|| args.get("Cwd"))
                .and_then(|v| v.as_str())
                .unwrap_or(".");
            if cmd.trim().is_empty() {
                Err("Missing required 'command' parameter".to_string())
            } else if let Err(e) = is_command_safe(cmd) {
                Err(e)
            } else {
                match is_path_allowed(cwd, cfg) {
                    Ok(cwd_path) => {
                        match tokio::process::Command::new("sh")
                            .arg("-c")
                            .arg(cmd)
                            .current_dir(&cwd_path)
                            .output()
                            .await
                        {
                            Ok(out) => Ok(json!({
                                "exit_code": out.status.code(),
                                "stdout": String::from_utf8_lossy(&out.stdout).to_string(),
                                "stderr": String::from_utf8_lossy(&out.stderr).to_string()
                            })),
                            Err(e) => Err(e.to_string()),
                        }
                    }
                    Err(e) => Err(e),
                }
            }
        }
        "run_sql_query" => {
            let db_path = args.get("db_path").and_then(|v| v.as_str()).unwrap_or("");
            let query = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
            is_path_allowed(db_path, cfg).and_then(|path| {
                let conn = rusqlite::Connection::open(&path).map_err(|e| e.to_string())?;
                let mut stmt = conn.prepare(query).map_err(|e| e.to_string())?;
                let col_count = stmt.column_count();
                let col_names: Vec<String> = (0..col_count)
                    .map(|i| stmt.column_name(i).unwrap_or("").to_string())
                    .collect();
                let rows = stmt
                    .query_map([], |row| {
                        let mut map = serde_json::Map::new();
                        for (i, name) in col_names.iter().enumerate() {
                            let val: rusqlite::types::Value = row.get(i)?;
                            let jval = match val {
                                rusqlite::types::Value::Null => Value::Null,
                                rusqlite::types::Value::Integer(n) => json!(n),
                                rusqlite::types::Value::Real(f) => json!(f),
                                rusqlite::types::Value::Text(s) => json!(s),
                                rusqlite::types::Value::Blob(b) => json!(format!("<blob {} bytes>", b.len())),
                            };
                            map.insert(name.clone(), jval);
                        }
                        Ok(Value::Object(map))
                    })
                    .map_err(|e| e.to_string())?;
                let mut results = Vec::new();
                for r in rows.flatten() {
                    results.push(r);
                }
                Ok(json!({ "rows": results }))
            })
        }
        "mcp_rpc" => {
            let url = args.get("url").and_then(|v| v.as_str()).unwrap_or("");
            let method = args.get("method").and_then(|v| v.as_str()).unwrap_or("");
            let params = args.get("params").cloned().unwrap_or_else(|| json!({}));
            let timeout_ms = args.get("timeoutMs").and_then(|v| v.as_u64()).unwrap_or(15000);
            if url.is_empty() || method.is_empty() {
                Err("Missing required 'url' or 'method' parameter".to_string())
            } else {
                execute_mcp_sse_rpc(url, method, params, timeout_ms).await
            }
        }
        other => Err(format!("Unsupported tool: {}", other)),
    };

    match result {
        Ok(data) => json!({
            "type": "tool_response",
            "request_id": request_id,
            "success": true,
            "result": data
        }),
        Err(err) => json!({
            "type": "tool_response",
            "request_id": request_id,
            "success": false,
            "error": err
        }),
    }
}

fn backup_file(path: &Path) {
    if let Some(parent) = path.parent() {
        let backup_dir = parent.join(".backup");
        let _ = std::fs::create_dir_all(&backup_dir);
        if let Some(fname) = path.file_name().and_then(|n| n.to_str()) {
            let ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let backup_path = backup_dir.join(format!("{}.{}.bak", fname, ts));
            let _ = std::fs::copy(path, backup_path);
        }
    }
}

#[tauri::command]
pub async fn get_vector_client_status(
    state: tauri::State<'_, Arc<VectorClientState>>,
) -> Result<VectorClientStatus, String> {
    let connected = *state.connected.lock().await;
    let server_url = state.config.lock().await.server_url.clone();
    let last_error = state.last_error.lock().await.clone();
    Ok(VectorClientStatus {
        connected,
        server_url,
        last_error,
    })
}

#[tauri::command]
pub async fn get_vector_client_config(
    state: tauri::State<'_, Arc<VectorClientState>>,
) -> Result<VectorClientConfig, String> {
    Ok(state.config.lock().await.clone())
}

#[tauri::command]
pub async fn save_vector_client_config(
    config: VectorClientConfig,
    state: tauri::State<'_, Arc<VectorClientState>>,
) -> Result<(), String> {
    save_config_to_disk(&config)?;
    *state.config.lock().await = config;
    state.restart_notify.notify_one();
    Ok(())
}
