use std::collections::HashSet;
use std::process::Command;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, WebviewBuilder, WebviewUrl};
use url::Url;

static TAB_COUNTER: AtomicUsize = AtomicUsize::new(1);
static ALLOWED_INSECURE_HOSTS: Mutex<Option<HashSet<String>>> = Mutex::new(None);
static LAST_HIDE_TIME: Mutex<Option<Instant>> = Mutex::new(None);

pub const OVERLAY_MODE_HIDDEN: u8 = 0;
pub const OVERLAY_MODE_URL_BAR: u8 = 1;
pub const OVERLAY_MODE_FULL: u8 = 2;

pub static OVERLAY_MODE: AtomicU8 = AtomicU8::new(OVERLAY_MODE_FULL);

const URL_BAR_OVERLAY_HEIGHT: f64 = 52.0;

/// Aligns the borderless overlay window strictly inside the main window's
/// client viewport (inner_position + inner_size), never covering the OS titlebar or borders.
pub fn sync_overlay_geometry(app: &AppHandle) {
    let mode = OVERLAY_MODE.load(Ordering::SeqCst);
    if mode == OVERLAY_MODE_HIDDEN {
        return;
    }

    if let (Some(main), Some(overlay)) = (app.get_window("main"), app.get_webview_window("overlay")) {
        if main.is_minimized().unwrap_or(false) {
            let _ = overlay.hide();
            return;
        }

        if let (Ok(inner_pos), Ok(inner_size)) = (main.inner_position(), main.inner_size()) {
            let scale = main.scale_factor().unwrap_or(1.0);
            let log_width = (inner_size.width as f64 / scale).max(1.0);
            let log_height = if mode == OVERLAY_MODE_URL_BAR {
                URL_BAR_OVERLAY_HEIGHT
            } else {
                (inner_size.height as f64 / scale).max(1.0)
            };

            let _ = overlay.set_position(inner_pos);
            let _ = overlay.set_size(tauri::LogicalSize::new(log_width, log_height));
        }
    }
}

/// Shows the floating address bar strip (height 52px) without re-emitting an event back to Angular.
pub fn show_overlay_url_bar_only(app: &AppHandle, focus: bool) {
    OVERLAY_MODE.store(OVERLAY_MODE_URL_BAR, Ordering::SeqCst);
    sync_overlay_geometry(app);
    if let Some(overlay) = app.get_webview_window("overlay") {
        let _ = overlay.show();
        if focus {
            let _ = overlay.set_focus();
        }
    }
}

/// Triggered from native GTK mouse hover at y <= 4: shows the bar without stealing input focus.
pub fn show_overlay_url_bar_from_hover(app: &AppHandle) {
    if OVERLAY_MODE.load(Ordering::SeqCst) != OVERLAY_MODE_HIDDEN {
        return;
    }
    if let Ok(guard) = LAST_HIDE_TIME.lock() {
        if let Some(last) = *guard {
            if last.elapsed() < Duration::from_millis(500) {
                return;
            }
        }
    }
    show_overlay_url_bar_only(app, false);
    if let Some(overlay) = app.get_webview_window("overlay") {
        let _ = overlay.emit("hover-address-bar", ());
    }
}

/// Triggered from native GTK Ctrl+L shortcut: shows the bar and focuses the URL input.
pub fn show_overlay_url_bar_from_shortcut(app: &AppHandle) {
    show_overlay_url_bar_only(app, true);
    if let Some(overlay) = app.get_webview_window("overlay") {
        let _ = overlay.emit("focus-address-bar", ());
    }
}

/// Triggered from native GTK Ctrl+\ shortcut: expands overlay to full viewport and opens drawer.
pub fn show_overlay_drawer_from_shortcut(app: &AppHandle) {
    show_overlay_full(app);
    if let Some(overlay) = app.get_webview_window("overlay") {
        let _ = overlay.emit("open-tab-drawer", ());
    }
}

/// Expands overlay to fill the entire client viewport (for Start Screen, Tab Drawer, or TLS warning).
pub fn show_overlay_full(app: &AppHandle) {
    OVERLAY_MODE.store(OVERLAY_MODE_FULL, Ordering::SeqCst);
    sync_overlay_geometry(app);
    if let Some(overlay) = app.get_webview_window("overlay") {
        let _ = overlay.show();
        let _ = overlay.set_focus();
    }
}

/// Hides the overlay window so 100% of clicks and scrolls go directly to the underlying webpage.
pub fn hide_overlay_window(app: &AppHandle) {
    OVERLAY_MODE.store(OVERLAY_MODE_HIDDEN, Ordering::SeqCst);
    if let Ok(mut guard) = LAST_HIDE_TIME.lock() {
        *guard = Some(Instant::now());
    }
    if let Some(overlay) = app.get_webview_window("overlay") {
        let _ = overlay.hide();
    }
    if let Some(main) = app.get_window("main") {
        let _ = main.set_focus();
    }
}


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
pub fn open_tab(app: AppHandle, url: String, tab_id: Option<String>) -> Result<String, String> {
    let tab_id = tab_id.unwrap_or_else(|| {
        let tab_num = TAB_COUNTER.fetch_add(1, Ordering::SeqCst);
        format!("tab-{}", tab_num)
    });

    let parsed_url = if !url.starts_with("http://") && !url.starts_with("https://") {
        Url::parse(&format!("https://{}", url)).map_err(|e| e.to_string())?
    } else {
        Url::parse(&url).map_err(|e| e.to_string())?
    };

    let main_window = app.get_window("main").ok_or("Main window not found")?;

    // Initialization script:
    // 1. Auto-recovery for broken Service Workers (504 / FetchEvent errors).
    // 2. Chrome-like viewport scrollbar placement: WebKitGTK moves the root vertical scrollbar
    //    to the left on <html dir="rtl"> pages (causing right-edge repaint artifacts on X11).
    //    Keeping the dir="rtl" attribute while setting html CSS direction to ltr and body to rtl
    //    preserves all RTL layouts/selectors while keeping the scrollbar on the right like Chrome.
    let auto_recovery_script = r#"
        (function() {
            function normalizeViewportScrollbar() {
                var html = document.documentElement;
                var body = document.body;
                if (!html || !body) return;
                if (getComputedStyle(html).direction === 'rtl') {
                    var bodyWasRtl = getComputedStyle(body).direction === 'rtl';
                    html.style.setProperty('direction', 'ltr', 'important');
                    if (bodyWasRtl) {
                        body.style.setProperty('direction', 'rtl', 'important');
                    }
                }
            }

            if (document.readyState === 'loading') {
                document.addEventListener('DOMContentLoaded', normalizeViewportScrollbar);
            } else {
                normalizeViewportScrollbar();
            }
            window.addEventListener('load', normalizeViewportScrollbar);

            if (typeof MutationObserver !== 'undefined') {
                var attachObserver = function() {
                    if (!document.documentElement) return;
                    var obs = new MutationObserver(normalizeViewportScrollbar);
                    obs.observe(document.documentElement, {
                        attributes: true,
                        attributeFilter: ['dir', 'style', 'class']
                    });
                };
                if (document.documentElement) {
                    attachObserver();
                } else {
                    document.addEventListener('DOMContentLoaded', attachObserver);
                }
            }

            if ('serviceWorker' in navigator) {
                // Intercept unhandled errors from broken Service Workers
                window.addEventListener('error', function(event) {
                    var msg = (event && event.message) ? event.message : '';
                    if (msg.includes('FetchEvent') || msg.includes('fetchAndCacheOnce') || msg.includes('504')) {
                        navigator.serviceWorker.getRegistrations().then(function(registrations) {
                            var unregisterPromises = registrations.map(function(reg) { return reg.unregister(); });
                            Promise.all(unregisterPromises).then(function() {
                                window.location.reload();
                            });
                        });
                    }
                });

                // Also check if document body contains Service Worker error page text on DOMContentLoaded
                document.addEventListener('DOMContentLoaded', function() {
                    var bodyText = document.body ? document.body.innerText : '';
                    if (bodyText.includes('FetchEvent.respondWith') || (bodyText.includes('504') && bodyText.includes('Gateway Timeout'))) {
                        navigator.serviceWorker.getRegistrations().then(function(registrations) {
                            var unregisterPromises = registrations.map(function(reg) { return reg.unregister(); });
                            Promise.all(unregisterPromises).then(function() {
                                window.location.reload();
                            });
                        });
                    }
                });
            }
        })();
    "#;

    // Hide other existing tab webviews so the newly opened tab is exclusively visible
    for (label, wv) in app.webviews() {
        if label.starts_with("tab-") && label != tab_id {
            let _ = wv.hide();
        }
    }

    let inner_size = main_window.inner_size().unwrap_or(tauri::PhysicalSize::new(1280, 800));
    let scale_factor = main_window.scale_factor().unwrap_or(1.0);
    let log_width = inner_size.width as f64 / scale_factor;
    let log_height = inner_size.height as f64 / scale_factor;

    let tab_webview = main_window
        .add_child(
            WebviewBuilder::new(&tab_id, WebviewUrl::External(parsed_url))
                .user_agent(&get_user_agent())
                .initialization_script(auto_recovery_script)
                .auto_resize(),
            tauri::LogicalPosition::new(0.0, 0.0),
            tauri::LogicalSize::new(log_width, log_height),
        )
        .map_err(|e| e.to_string())?;

    #[cfg(target_os = "linux")]
    {
        use gtk::prelude::*;
        use gdk::keys::constants as keys;

        let app_handle = app.clone();
        let _ = tab_webview.with_webview(move |platform_webview| {
            let wv = platform_webview.inner();

            // Enforce LTR text direction so the vertical scrollbar stays strictly on the right side
            wv.set_direction(gtk::TextDirection::Ltr);
            if let Some(parent) = wv.parent() {
                parent.set_direction(gtk::TextDirection::Ltr);
            }

            if let Some(mgr) = wv.website_data_manager() {
                mgr.set_tls_errors_policy(webkit2gtk::TLSErrorsPolicy::Ignore);
            }
            wv.connect_load_failed_with_tls_errors(|_wv, _failing_uri, _certificate, _errors| {
                true
            });

            // Listen for mouse hover near the very top edge of the viewport (y <= 4) to reveal address bar overlay
            wv.add_events(gdk::EventMask::POINTER_MOTION_MASK);
            let app_for_motion = app_handle.clone();
            wv.connect_motion_notify_event(move |_wv, event| {
                let (_x, y) = event.position();
                if y <= 4.0 {
                    show_overlay_url_bar_from_hover(&app_for_motion);
                }
                glib::Propagation::Proceed
            });

            let app_for_keys = app_handle.clone();
            wv.connect_key_press_event(move |wv, event| {
                let keyval = event.keyval();
                let state = event.state();
                let is_ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
                let is_shift = state.contains(gdk::ModifierType::SHIFT_MASK);

                // Ctrl + Shift + R or Ctrl + F5 => Hard reload (bypass cache)
                if (is_ctrl && is_shift && (keyval == keys::r || keyval == keys::R))
                    || (is_ctrl && keyval == keys::F5)
                {
                    wv.reload_bypass_cache();
                    return glib::Propagation::Stop;
                }

                // F5 or Ctrl + R => Normal reload
                if (!is_ctrl && keyval == keys::F5)
                    || (is_ctrl && !is_shift && (keyval == keys::r || keyval == keys::R))
                {
                    wv.reload();
                    return glib::Propagation::Stop;
                }

                // Ctrl + L => Reveal floating address bar overlay and focus URL input
                if is_ctrl && !is_shift && (keyval == keys::l || keyval == keys::L) {
                    show_overlay_url_bar_from_shortcut(&app_for_keys);
                    return glib::Propagation::Stop;
                }

                // Ctrl + \ => Reveal vertical tab drawer overlay
                if is_ctrl && (keyval == keys::backslash || keyval == keys::bar) {
                    show_overlay_drawer_from_shortcut(&app_for_keys);
                    return glib::Propagation::Stop;
                }

                // Ctrl + T => Open new empty tab
                if is_ctrl && !is_shift && (keyval == keys::t || keyval == keys::T) {
                    show_overlay_full(&app_for_keys);
                    if let Some(overlay) = app_for_keys.get_webview_window("overlay") {
                        let _ = overlay.emit("new-tab-request", ());
                    }
                    return glib::Propagation::Stop;
                }

                // Ctrl + Shift + Delete => Clear browsing data
                if is_ctrl && is_shift && (keyval == keys::Delete || keyval == keys::KP_Delete) {
                    let _ = app_for_keys.emit("clear-browsing-data-request", ());
                    return glib::Propagation::Stop;
                }

                glib::Propagation::Proceed
            });
        });
    }

    // Hide overlay window so website occupies 100% of the client viewport
    hide_overlay_window(&app);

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
    for (label, wv) in app.webviews() {
        if label.starts_with("tab-") {
            if label == tab_id {
                let _ = wv.show();
                let _ = wv.set_focus();
            } else {
                let _ = wv.hide();
            }
        }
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

    let target_wv = app.get_webview(&tab_id).or_else(|| {
        app.webviews().into_iter().find(|(k, _)| k.starts_with("tab-")).map(|(_, v)| v)
    });

    if let Some(wv) = target_wv {
        wv.navigate(parsed_url)
            .map_err(|e| e.to_string())?;
    } else {
        // Fallback: if webview was not created yet, open it
        let _ = open_tab(app.clone(), url, Some(tab_id));
    }
    hide_overlay_window(&app);
    Ok(())
}

#[tauri::command]
pub fn reload_tab(app: AppHandle, tab_id: Option<String>, bypass_cache: bool) -> Result<(), String> {
    let target_wv = if let Some(ref id) = tab_id {
        app.get_webview(id).or_else(|| {
            app.webviews().into_iter().find(|(k, _)| k.starts_with("tab-")).map(|(_, v)| v)
        })
    } else {
        app.webviews().into_iter().find(|(k, _)| k.starts_with("tab-")).map(|(_, v)| v)
    };

    if let Some(wv) = target_wv {
        #[cfg(target_os = "linux")]
        {
            use webkit2gtk::WebViewExt;
            let _ = wv.with_webview(move |platform_webview| {
                let inner = platform_webview.inner();
                if bypass_cache {
                    inner.reload_bypass_cache();
                } else {
                    inner.reload();
                }
            });
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = wv.eval("window.location.reload()");
        }
    }
    Ok(())
}

#[tauri::command]
pub fn clear_browsing_data(app: AppHandle) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        use webkit2gtk::WebsiteDataManagerExtManual;
        for (label, wv) in app.webviews() {
            if label.starts_with("tab-") {
                let _ = wv.with_webview(|platform_webview| {
                    let inner = platform_webview.inner();
                    if let Some(mgr) = inner.website_data_manager() {
                        let data_types = webkit2gtk::WebsiteDataTypes::ALL;
                        let timespan = glib::TimeSpan::from_seconds(0);
                        mgr.clear(data_types, timespan, webkit2gtk::gio::Cancellable::NONE, |_| {});
                    }
                });
                break;
            }
        }
    }

    if let Ok(home) = std::env::var("HOME") {
        let base_path = std::path::PathBuf::from(home).join(".local/share/com.ori.tauri-app");
        let dirs_to_remove = ["WebKitCache", "serviceworkers", "CacheStorage", "storage"];
        for dir in &dirs_to_remove {
            let target = base_path.join(dir);
            if target.exists() {
                let _ = std::fs::remove_dir_all(target);
            }
        }
    }

    Ok(())
}

#[tauri::command]
pub fn show_overlay(app: AppHandle, mode: String) -> Result<(), String> {
    match mode.as_str() {
        "drawer" | "full" => show_overlay_full(&app),
        "url_bar_focus" => show_overlay_url_bar_only(&app, true),
        _ => show_overlay_url_bar_only(&app, false),
    }
    Ok(())
}

#[tauri::command]
pub fn hide_overlay(app: AppHandle) -> Result<(), String> {
    hide_overlay_window(&app);
    Ok(())
}