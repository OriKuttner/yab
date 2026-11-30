use std::collections::HashSet;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Manager, WebviewBuilder, WebviewUrl};
use url::Url;

static TAB_COUNTER: AtomicUsize = AtomicUsize::new(1);
static ALLOWED_INSECURE_HOSTS: Mutex<Option<HashSet<String>>> = Mutex::new(None);

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct TlsCheckResult {
    pub is_valid: bool,
    pub error_code: String,
    pub domain: String,
    pub certificate_subject: String,
    pub certificate_issuer: String,
    pub alt_names: Vec<String>,
    pub details: String,
}

fn get_allowed_hosts() -> std::sync::MutexGuard<'static, Option<HashSet<String>>> {
    let mut guard = ALLOWED_INSECURE_HOSTS.lock().unwrap();
    if guard.is_none() {
        *guard = Some(HashSet::new());
    }
    guard
}

#[cfg(target_os = "linux")]
use webkit2gtk::{WebsiteDataManagerExt, WebViewExt};

#[tauri::command]
pub fn allow_insecure_host(host: String) {
    let mut guard = get_allowed_hosts();
    if let Some(ref mut set) = *guard {
        set.insert(host.to_lowercase());
    }
}

#[tauri::command]
pub fn check_tls_certificate(url: String) -> TlsCheckResult {
    let parsed = match Url::parse(&url) {
        Ok(u) => u,
        Err(_) => {
            return TlsCheckResult {
                is_valid: true,
                error_code: String::new(),
                domain: String::new(),
                certificate_subject: String::new(),
                certificate_issuer: String::new(),
                alt_names: Vec::new(),
                details: String::new(),
            };
        }
    };

    if parsed.scheme() != "https" {
        return TlsCheckResult {
            is_valid: true,
            error_code: String::new(),
            domain: parsed.host_str().unwrap_or("").to_string(),
            certificate_subject: String::new(),
            certificate_issuer: String::new(),
            alt_names: Vec::new(),
            details: String::new(),
        };
    }

    let host = parsed.host_str().unwrap_or("").to_string();
    let port = parsed.port().unwrap_or(443);

    // If host was already allowed by user, pass
    {
        let guard = get_allowed_hosts();
        if let Some(ref set) = *guard {
            if set.contains(&host.to_lowercase()) {
                return TlsCheckResult {
                    is_valid: true,
                    error_code: String::new(),
                    domain: host,
                    certificate_subject: String::new(),
                    certificate_issuer: String::new(),
                    alt_names: Vec::new(),
                    details: String::new(),
                };
            }
        }
    }

    // Inspect server TLS certificate via openssl command
    let target = format!("{}:{}", host, port);
    let output = Command::new("sh")
        .arg("-c")
        .arg(format!(
            "echo | openssl s_client -connect {} -servername {} 2>/dev/null | openssl x509 -noout -subject -issuer -ext subjectAltName",
            target, host
        ))
        .output();

    if let Ok(out) = output {
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        if !stdout.trim().is_empty() {
            let mut subject = String::new();
            let mut issuer = String::new();
            let mut alt_names = Vec::new();

            for line in stdout.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with("subject=") {
                    subject = trimmed.trim_start_matches("subject=").trim().to_string();
                    if let Some(cn) = subject.split("CN = ").nth(1) {
                        subject = cn.split(',').next().unwrap_or(cn).trim().to_string();
                    }
                } else if trimmed.starts_with("issuer=") {
                    issuer = trimmed.trim_start_matches("issuer=").trim().to_string();
                } else if trimmed.starts_with("DNS:") || trimmed.contains("DNS:") {
                    for part in trimmed.split(',') {
                        let p = part.trim();
                        if let Some(dns) = p.strip_prefix("DNS:") {
                            alt_names.push(dns.trim().to_string());
                        }
                    }
                }
            }

            // Check domain match against Subject CN and Alternative Names
            let host_lower = host.to_lowercase();
            let mut matched = false;

            if !subject.is_empty() {
                let subj_lower = subject.to_lowercase();
                if subj_lower == host_lower || (subj_lower.starts_with("*.") && host_lower.ends_with(&subj_lower[1..])) {
                    matched = true;
                }
            }

            for alt in &alt_names {
                let alt_lower = alt.to_lowercase();
                if alt_lower == host_lower || (alt_lower.starts_with("*.") && host_lower.ends_with(&alt_lower[1..])) {
                    matched = true;
                    break;
                }
            }

            if !matched && (!subject.is_empty() || !alt_names.is_empty()) {
                return TlsCheckResult {
                    is_valid: false,
                    error_code: "NET::ERR_CERT_COMMON_NAME_INVALID".to_string(),
                    domain: host.clone(),
                    certificate_subject: subject.clone(),
                    certificate_issuer: issuer,
                    alt_names,
                    details: format!(
                        "This server could not prove that it is {}; its security certificate is from {}. This may be caused by a misconfiguration or an attacker intercepting your connection.",
                        host, subject
                    ),
                };
            }
        }
    }

    TlsCheckResult {
        is_valid: true,
        error_code: String::new(),
        domain: host,
        certificate_subject: String::new(),
        certificate_issuer: String::new(),
        alt_names: Vec::new(),
        details: String::new(),
    }
}

#[tauri::command]
pub fn get_user_agent() -> String {
    let version = env!("CARGO_PKG_VERSION");
    format!(
        "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 VectorBrowser/{}",
        version
    )
}

#[tauri::command]
pub fn open_tab(app: AppHandle, url: String) -> Result<String, String> {
    let tab_num = TAB_COUNTER.fetch_add(1, Ordering::SeqCst);
    let tab_id = format!("tab-{}", tab_num);

    let parsed_url = if !url.starts_with("http://") && !url.starts_with("https://") {
        Url::parse(&format!("https://{}", url)).map_err(|e| e.to_string())?
    } else {
        Url::parse(&url).map_err(|e| e.to_string())?
    };

    let main_window = app.get_window("main").ok_or("Main window not found")?;

    // Create child webview attached to the main window.
    // Top offset is set to 3px to maintain an invisible hover strip at the very top.
    let tab_webview = main_window
        .add_child(
            WebviewBuilder::new(&tab_id, WebviewUrl::External(parsed_url))
                .user_agent(&get_user_agent())
                .auto_resize(),
            tauri::LogicalPosition::new(0.0, 42.0),
            tauri::LogicalSize::new(
                main_window.inner_size().map_err(|e| e.to_string())?.width as f64,
                (main_window.inner_size().map_err(|e| e.to_string())?.height as f64) - 42.0,
            ),
        )
        .map_err(|e| e.to_string())?;

    #[cfg(target_os = "linux")]
    {
        let _ = tab_webview.with_webview(|platform_webview| {
            let wv = platform_webview.inner();
            if let Some(mgr) = wv.website_data_manager() {
                mgr.set_tls_errors_policy(webkit2gtk::TLSErrorsPolicy::Ignore);
            }
            wv.connect_load_failed_with_tls_errors(|_wv, _failing_uri, _certificate, _errors| {
                true
            });
        });
    }

    Ok(tab_id)
}

#[tauri::command]
pub fn close_tab(app: AppHandle, tab_id: String) -> Result<(), String> {
    if let Some(wv) = app.get_webview(&tab_id) {
        wv.close().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn switch_tab(app: AppHandle, tab_id: String) -> Result<(), String> {
    if let Some(wv) = app.get_webview(&tab_id) {
        wv.set_focus().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn navigate_tab(app: AppHandle, tab_id: String, url: String) -> Result<(), String> {
    let parsed_url = if !url.starts_with("http://") && !url.starts_with("https://") {
        Url::parse(&format!("https://{}", url)).map_err(|e| e.to_string())?
    } else {
        Url::parse(&url).map_err(|e| e.to_string())?
    };

    if let Some(wv) = app.get_webview(&tab_id) {
        wv.navigate(parsed_url)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}