use std::collections::HashSet;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, WebviewBuilder, WebviewUrl};
use url::Url;

static TAB_COUNTER: AtomicUsize = AtomicUsize::new(1);
static ALLOWED_INSECURE_HOSTS: Mutex<Option<HashSet<String>>> = Mutex::new(None);
static LAST_HIDE_TIME: Mutex<Option<Instant>> = Mutex::new(None);
static ACTIVE_TAB_ID: Mutex<Option<String>> = Mutex::new(None);
#[cfg(target_os = "linux")]
static FAVICON_DB_INIT: AtomicBool = AtomicBool::new(false);
#[cfg(target_os = "linux")]
static COOKIE_STORAGE_INIT: AtomicBool = AtomicBool::new(false);

pub const OVERLAY_MODE_HIDDEN: u8 = 0;
pub const OVERLAY_MODE_URL_BAR: u8 = 1;
pub const OVERLAY_MODE_FULL: u8 = 2;

pub const RTL_SHIFT_ARROW_SCRIPT: &str = r#"
(function() {
  if (window.__yabRtlShiftArrowInit) return;
  window.__yabRtlShiftArrowInit = true;
  var rtlRegex = /[\u0590-\u05FF\u0600-\u06FF]/;

  document.addEventListener('keydown', function(e) {
    if (!e.shiftKey || e.ctrlKey || e.altKey || e.metaKey) return;
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
    var el = e.target;
    if (!el || el.nodeType !== 1) el = document.activeElement;
    if (!el || el.nodeType !== 1) return;
    var dir = window.getComputedStyle(el).direction;

    if (el.isContentEditable) {
      var sel = window.getSelection();
      if (!sel || typeof sel.modify !== 'function') return;
      var nodeText = (sel.anchorNode && sel.anchorNode.textContent) || el.textContent || '';
      if (dir !== 'rtl' && !rtlRegex.test(nodeText)) return;
      e.preventDefault();
      sel.modify('extend', e.key === 'ArrowLeft' ? 'forward' : 'backward', 'character');
      return;
    }

    if ((el.tagName === 'TEXTAREA' || el.tagName === 'INPUT') && typeof el.selectionStart === 'number') {
      if (dir !== 'rtl' && !rtlRegex.test(el.value || '')) return;
      e.preventDefault();
      var start = el.selectionStart;
      var end = el.selectionEnd;
      var selDir = el.selectionDirection || 'none';
      var len = el.value.length;
      var delta = e.key === 'ArrowLeft' ? 1 : -1;

      if (start === end) {
        var next = Math.max(0, Math.min(len, start + delta));
        if (delta > 0) el.setSelectionRange(start, next, 'forward');
        else el.setSelectionRange(next, end, 'backward');
      } else if (selDir === 'backward') {
        var nextStart = Math.max(0, Math.min(len, start + delta));
        if (nextStart <= end) el.setSelectionRange(nextStart, end, nextStart === end ? 'none' : 'backward');
        else el.setSelectionRange(end, nextStart, 'forward');
      } else {
        var nextEnd = Math.max(0, Math.min(len, end + delta));
        if (nextEnd >= start) el.setSelectionRange(start, nextEnd, nextEnd === start ? 'none' : 'forward');
        else el.setSelectionRange(nextEnd, start, 'backward');
      }
    }
  }, true);
})();
"#;

pub static OVERLAY_MODE: AtomicU8 = AtomicU8::new(OVERLAY_MODE_FULL);

const DEFAULT_URL_BAR_OVERLAY_HEIGHT: usize = 52;
static OVERLAY_URL_BAR_HEIGHT: AtomicUsize = AtomicUsize::new(DEFAULT_URL_BAR_OVERLAY_HEIGHT);
static IS_FULLSCREEN: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "linux")]
pub fn configure_persistent_cookies(mgr: &webkit2gtk::WebsiteDataManager) {
    use webkit2gtk::CookieManagerExt;

    if let Some(cookie_mgr) = mgr.cookie_manager() {
        if let Ok(home) = std::env::var("HOME") {
            let data_dir = std::path::PathBuf::from(home).join(".local/share/yab");
            let _ = std::fs::create_dir_all(&data_dir);
            let cookie_db = data_dir.join("cookies.sqlite");
            if let Some(path_str) = cookie_db.to_str() {
                cookie_mgr.set_persistent_storage(
                    path_str,
                    webkit2gtk::CookiePersistentStorage::Sqlite,
                );
            }
        }
        cookie_mgr.set_accept_policy(webkit2gtk::CookieAcceptPolicy::Always);
    }
}

fn set_active_tab_id(id: Option<String>) {
    if let Ok(mut guard) = ACTIVE_TAB_ID.lock() {
        *guard = id;
    }
}

fn is_active_tab(tab_id: &str) -> bool {
    ACTIVE_TAB_ID
        .lock()
        .ok()
        .and_then(|g| g.as_deref().map(|active| active == tab_id))
        .unwrap_or(false)
}

pub fn update_main_window_title(app: &AppHandle, page_title: Option<&str>) {
    if let Some(main) = app.get_window("main") {
        let title = match page_title.map(str::trim).filter(|t| !t.is_empty()) {
            Some(t) => t.to_string(),
            None => "Vector Browser".to_string(),
        };
        let _ = main.set_title(&title);
    }
}

#[cfg(target_os = "linux")]
#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct TabFaviconPayload {
    tab_id: String,
    favicon: String,
}

#[cfg(target_os = "linux")]
fn surface_to_pixbuf_and_data_url(
    surface: gdk::cairo::Surface,
) -> Option<(gdk::gdk_pixbuf::Pixbuf, String)> {
    let img = gdk::cairo::ImageSurface::try_from(surface).ok()?;
    let w = img.width();
    let h = img.height();
    if w <= 0 || h <= 0 {
        return None;
    }
    let pixbuf = gdk::pixbuf_get_from_surface(&img, 0, 0, w, h)?;
    let png_bytes = pixbuf.save_to_bufferv("png", &[]).ok()?;
    let b64 = glib::base64_encode(&png_bytes);
    let data_url = format!("data:image/png;base64,{}", b64);
    Some((pixbuf, data_url))
}

#[cfg(target_os = "linux")]
fn extract_favicon_from_webview(
    webview: &webkit2gtk::WebView,
) -> Option<(gdk::gdk_pixbuf::Pixbuf, String)> {
    let surface = webview.favicon()?;
    surface_to_pixbuf_and_data_url(surface)
}

#[cfg(target_os = "linux")]
fn apply_favicon(
    app: &AppHandle,
    tab_id: &str,
    page_uri: Option<&str>,
    pixbuf: gdk::gdk_pixbuf::Pixbuf,
    data_url: String,
) {
    if let Some(uri) = page_uri {
        crate::history::update_history_favicon(uri, &data_url);
    }
    if is_active_tab(tab_id) {
        update_main_window_icon(app, Some(&pixbuf));
    }
    if let Some(overlay) = app.get_webview_window("overlay") {
        let _ = overlay.emit(
            "tab-favicon-changed",
            TabFaviconPayload {
                tab_id: tab_id.to_string(),
                favicon: data_url,
            },
        );
    }
}

#[cfg(target_os = "linux")]
fn sync_webview_favicon(app: &AppHandle, tab_id: &str, webview: &webkit2gtk::WebView) {
    use webkit2gtk::{FaviconDatabaseExt, WebContextExt};

    let current_uri = webview.uri().map(|u| u.to_string());

    if let Some((pixbuf, data_url)) = extract_favicon_from_webview(webview) {
        apply_favicon(app, tab_id, current_uri.as_deref(), pixbuf, data_url);
        return;
    }

    // Fallback for cached favicons: query WebKitGTK's FaviconDatabase directly by current URI
    if let (Some(ctx), Some(uri_str)) = (webview.context(), current_uri) {
        if !uri_str.trim().is_empty() {
            if let Some(db) = ctx.favicon_database() {
                let app_clone = app.clone();
                let id_clone = tab_id.to_string();
                let uri_clone = uri_str.clone();
                db.favicon(&uri_str, webkit2gtk::gio::Cancellable::NONE, move |res| {
                    if let Ok(surface) = res {
                        if let Some((pixbuf, data_url)) = surface_to_pixbuf_and_data_url(surface) {
                            apply_favicon(&app_clone, &id_clone, Some(&uri_clone), pixbuf, data_url);
                        }
                    }
                });
            }
        }
    }
}

#[tauri::command]
pub fn sync_all_favicons(app: AppHandle) {
    #[cfg(target_os = "linux")]
    {
        for (label, wv) in app.webviews() {
            if label == "main" || label == "overlay" {
                continue;
            }
            let app_clone = app.clone();
            let label_clone = label.clone();
            let _ = wv.with_webview(move |platform_wv| {
                use glib::prelude::Cast;
                if let Ok(webkit_wv) = platform_wv.inner().downcast::<webkit2gtk::WebView>() {
                    sync_webview_favicon(&app_clone, &label_clone, &webkit_wv);
                }
            });
            let _ = wv.eval(
                r#"(function(){
                    try {
                        var el = document.querySelector('link[rel~="icon"], link[rel="shortcut icon"], link[rel="apple-touch-icon"]');
                        var href = el && el.href ? el.href : (location.protocol.indexOf('http') === 0 ? new URL('/favicon.ico', location.origin).href : '');
                        if (href && window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.vectorFavicon) {
                            window.webkit.messageHandlers.vectorFavicon.postMessage(href);
                        }
                    } catch(e) {}
                })();"#,
            );
        }
    }
}

static TAB_FAVICON_BYTES: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, Vec<u8>>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

#[cfg(target_os = "linux")]
pub fn update_main_window_icon(app: &AppHandle, pixbuf: Option<&gdk::gdk_pixbuf::Pixbuf>) {
    use gdk::gdk_pixbuf::prelude::PixbufLoaderExt;
    use gtk::prelude::GtkWindowExt;

    if let Some(main) = app.get_window("main") {
        if let Ok(main_gtk) = main.gtk_window() {
            if let Some(pb) = pixbuf {
                main_gtk.set_icon(Some(pb));
            } else {
                if let Ok(active_guard) = ACTIVE_TAB_ID.lock() {
                    if let Some(active_id) = active_guard.as_deref() {
                        if let Ok(cache) = TAB_FAVICON_BYTES.lock() {
                            if let Some(cached_bytes) = cache.get(active_id) {
                                let loader = gdk::gdk_pixbuf::PixbufLoader::new();
                                if loader.write(cached_bytes).is_ok() && loader.close().is_ok() {
                                    if let Some(cached_pb) = loader.pixbuf() {
                                        main_gtk.set_icon(Some(&cached_pb));
                                        return;
                                    }
                                }
                            }
                        }
                    }
                }
                static DEFAULT_ICON_BYTES: &[u8] = include_bytes!("../icons/128x128.png");
                let loader = gdk::gdk_pixbuf::PixbufLoader::new();
                if loader.write(DEFAULT_ICON_BYTES).is_ok() && loader.close().is_ok() {
                    if let Some(default_pb) = loader.pixbuf() {
                        main_gtk.set_icon(Some(&default_pb));
                    }
                }
            }
        }
    }
}

pub(crate) fn get_active_tab_webview(app: &AppHandle, preferred_id: Option<&str>) -> Option<tauri::Webview> {
    if let Some(id) = preferred_id {
        if let Some(wv) = app.get_webview(id) {
            return Some(wv);
        }
    }
    if let Ok(guard) = ACTIVE_TAB_ID.lock() {
        if let Some(ref id) = *guard {
            if let Some(wv) = app.get_webview(id) {
                return Some(wv);
            }
        }
    }
    app.webviews()
        .into_iter()
        .find(|(k, _)| k.starts_with("tab-"))
        .map(|(_, v)| v)
}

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
            let max_height = (inner_size.height as f64 / scale).max(1.0);
            let log_height = if mode == OVERLAY_MODE_URL_BAR {
                let requested = OVERLAY_URL_BAR_HEIGHT
                    .load(Ordering::SeqCst)
                    .max(DEFAULT_URL_BAR_OVERLAY_HEIGHT) as f64;
                requested.min(max_height)
            } else {
                max_height
            };

            let _ = overlay.set_position(inner_pos);
            let _ = overlay.set_size(tauri::LogicalSize::new(log_width, log_height));
        }
    }
}

fn present_overlay_window(app: &AppHandle, focus: bool, timestamp: Option<u32>) {
    if let Some(overlay) = app.get_webview_window("overlay") {
        let _ = overlay.show();
        #[cfg(target_os = "linux")]
        {
            use gtk::prelude::*;
            let _ = overlay.with_webview(|platform_webview| {
                platform_webview.inner().queue_draw();
            });
            if let Ok(overlay_gtk) = overlay.gtk_window() {
                overlay_gtk.queue_draw();
                if focus {
                    if let Some(ts) = timestamp {
                        overlay_gtk.present_with_time(ts);
                    } else {
                        overlay_gtk.present();
                    }
                }
            }
        }
        if focus {
            let _ = overlay.set_focus();
        }
    }
}

/// Shows the floating address bar strip without re-emitting an event back to Angular.
pub fn show_overlay_url_bar_only(app: &AppHandle, focus: bool) {
    if OVERLAY_MODE.load(Ordering::SeqCst) == OVERLAY_MODE_HIDDEN {
        OVERLAY_URL_BAR_HEIGHT.store(DEFAULT_URL_BAR_OVERLAY_HEIGHT, Ordering::SeqCst);
    }
    OVERLAY_MODE.store(OVERLAY_MODE_URL_BAR, Ordering::SeqCst);
    sync_overlay_geometry(app);
    present_overlay_window(app, focus, None);
}

/// Shows the floating URL bar / top overlay strip expanded to a specific height (e.g. for password prompts or find bar).
pub fn show_overlay_url_bar_with_height(app: &AppHandle, height: f64, focus: bool) {
    show_overlay_url_bar_with_height_and_time(app, height, focus, None);
}

pub fn show_overlay_url_bar_with_height_and_time(
    app: &AppHandle,
    height: f64,
    focus: bool,
    timestamp: Option<u32>,
) {
    let target_h = (height.round() as usize).max(DEFAULT_URL_BAR_OVERLAY_HEIGHT);
    OVERLAY_URL_BAR_HEIGHT.store(target_h, Ordering::SeqCst);
    if OVERLAY_MODE.load(Ordering::SeqCst) != OVERLAY_MODE_FULL {
        OVERLAY_MODE.store(OVERLAY_MODE_URL_BAR, Ordering::SeqCst);
    }
    sync_overlay_geometry(app);
    present_overlay_window(app, focus, timestamp);
}

/// Triggered from native GTK mouse hover at y <= 4: shows the bar without stealing input focus.
pub fn show_overlay_url_bar_from_hover(app: &AppHandle) {
    if IS_FULLSCREEN.load(Ordering::SeqCst) {
        return;
    }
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

/// Triggered from native GTK mouse hover in the top-left corner (x <= 12, y <= 12):
/// uses the exact same overlay reveal path as Ctrl+T (with X11 event timestamp).
pub fn show_overlay_drawer_from_hover(app: &AppHandle, timestamp: Option<u32>) {
    if IS_FULLSCREEN.load(Ordering::SeqCst) {
        return;
    }
    if OVERLAY_MODE.load(Ordering::SeqCst) == OVERLAY_MODE_FULL {
        return;
    }
    if let Ok(guard) = LAST_HIDE_TIME.lock() {
        if let Some(last) = *guard {
            if last.elapsed() < Duration::from_millis(500) {
                return;
            }
        }
    }
    show_overlay_drawer_from_shortcut(app, timestamp);
}

/// Triggered from native GTK Ctrl+L / Alt+D / Alt+/ shortcut: shows the bar and focuses the URL input.
pub fn show_overlay_url_bar_from_shortcut(app: &AppHandle, timestamp: Option<u32>) {
    if OVERLAY_MODE.load(Ordering::SeqCst) == OVERLAY_MODE_HIDDEN {
        OVERLAY_URL_BAR_HEIGHT.store(DEFAULT_URL_BAR_OVERLAY_HEIGHT, Ordering::SeqCst);
    }
    OVERLAY_MODE.store(OVERLAY_MODE_URL_BAR, Ordering::SeqCst);
    sync_overlay_geometry(app);
    present_overlay_window(app, true, timestamp);
    if let Some(overlay) = app.get_webview_window("overlay") {
        let _ = overlay.emit("focus-address-bar", ());
    }
}

/// Triggered from native GTK Ctrl+T / Ctrl+\ / Ctrl+Shift+L / Alt+W shortcut: expands overlay and opens drawer.
pub fn show_overlay_drawer_from_shortcut(app: &AppHandle, timestamp: Option<u32>) {
    show_overlay_full_with_time(app, timestamp);
    if let Some(overlay) = app.get_webview_window("overlay") {
        let _ = overlay.emit("open-tab-drawer", ());
    }
}

/// Expands overlay to fill the entire client viewport (for Start Screen, Tab Drawer, or TLS warning).
pub fn show_overlay_full(app: &AppHandle) {
    show_overlay_full_with_time(app, None);
}

pub fn show_overlay_full_with_time(app: &AppHandle, timestamp: Option<u32>) {
    OVERLAY_MODE.store(OVERLAY_MODE_FULL, Ordering::SeqCst);
    sync_overlay_geometry(app);
    present_overlay_window(app, true, timestamp);
    #[cfg(target_os = "linux")]
    if let Some(overlay) = app.get_webview_window("overlay") {
        let _ = overlay.with_webview(|platform_webview| {
            use gtk::prelude::WidgetExt;
            platform_webview.inner().queue_draw();
        });
    }
}

/// Hides the overlay window so 100% of clicks and scrolls go directly to the underlying webpage.
pub fn hide_overlay_window(app: &AppHandle) {
    OVERLAY_MODE.store(OVERLAY_MODE_HIDDEN, Ordering::SeqCst);
    OVERLAY_URL_BAR_HEIGHT.store(DEFAULT_URL_BAR_OVERLAY_HEIGHT, Ordering::SeqCst);
    if let Ok(mut guard) = LAST_HIDE_TIME.lock() {
        *guard = Some(Instant::now());
    }
    if let Some(overlay) = app.get_webview_window("overlay") {
        let _ = overlay.hide();
    }
    let help_visible = app
        .get_webview_window("help-chat")
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false);
    if !help_visible {
        if let Some(main) = app.get_window("main") {
            let _ = main.set_focus();
        }
        if let Some(active_wv) = get_active_tab_webview(app, None) {
            let _ = active_wv.set_focus();
        }
    }
}

#[cfg(target_os = "linux")]
#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct TabNavStatePayload {
    tab_id: String,
    can_go_back: bool,
    can_go_forward: bool,
}

#[cfg(target_os = "linux")]
#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct TabZoomPayload {
    tab_id: String,
    zoom_percent: i32,
}

#[cfg(target_os = "linux")]
fn emit_nav_state(app: &AppHandle, tab_id: &str, webview: &webkit2gtk::WebView) {
    if let Some(overlay) = app.get_webview_window("overlay") {
        let _ = overlay.emit(
            "tab-nav-state-changed",
            TabNavStatePayload {
                tab_id: tab_id.to_string(),
                can_go_back: webview.can_go_back(),
                can_go_forward: webview.can_go_forward(),
            },
        );
    }
}

pub fn go_back_active_tab(app: &AppHandle, tab_id: Option<&str>) {
    if let Some(wv) = get_active_tab_webview(app, tab_id) {
        #[cfg(target_os = "linux")]
        {
            use webkit2gtk::WebViewExt;
            let app_clone = app.clone();
            let id_clone = wv.label().to_string();
            let _ = wv.with_webview(move |platform_webview| {
                let inner = platform_webview.inner();
                if inner.can_go_back() {
                    inner.go_back();
                }
                emit_nav_state(&app_clone, &id_clone, &inner);
            });
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = wv.eval("window.history.back()");
        }
    }
}

pub fn go_forward_active_tab(app: &AppHandle, tab_id: Option<&str>) {
    if let Some(wv) = get_active_tab_webview(app, tab_id) {
        #[cfg(target_os = "linux")]
        {
            use webkit2gtk::WebViewExt;
            let app_clone = app.clone();
            let id_clone = wv.label().to_string();
            let _ = wv.with_webview(move |platform_webview| {
                let inner = platform_webview.inner();
                if inner.can_go_forward() {
                    inner.go_forward();
                }
                emit_nav_state(&app_clone, &id_clone, &inner);
            });
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = wv.eval("window.history.forward()");
        }
    }
}

pub fn print_active_tab(app: &AppHandle, tab_id: Option<&str>) {
    if let Some(wv) = get_active_tab_webview(app, tab_id) {
        #[cfg(target_os = "linux")]
        {
            use webkit2gtk::PrintOperationExt;
            let app_clone = app.clone();
            let _ = wv.with_webview(move |platform_webview| {
                let inner = platform_webview.inner();
                let print_op = webkit2gtk::PrintOperation::new(&inner);
                let parent_win = app_clone
                    .get_window("main")
                    .and_then(|m| m.gtk_window().ok());
                print_op.run_dialog(parent_win.as_ref());
            });
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = wv.eval("window.print()");
        }
    }
}

/// Opens the WebKitGTK Web Inspector (DevTools) for the active tab.
pub fn open_devtools_active_tab(app: &AppHandle, tab_id: Option<&str>) {
    if let Some(wv) = get_active_tab_webview(app, tab_id) {
        #[cfg(target_os = "linux")]
        {
            let _ = wv.with_webview(move |platform_webview| {
                use webkit2gtk::{SettingsExt, WebInspectorExt, WebViewExt};
                let inner = platform_webview.inner();
                if let Some(settings) = WebViewExt::settings(&inner) {
                    settings.set_enable_developer_extras(true);
                }
                if let Some(inspector) = inner.inspector() {
                    inspector.show();
                }
            });
        }
    }
}

/// Captures a screenshot of the active tab, copies it to the GTK clipboard, and shows a toast.
pub fn screenshot_active_tab(app: &AppHandle, tab_id: Option<&str>) {
    if let Some(wv) = get_active_tab_webview(app, tab_id) {
        #[cfg(target_os = "linux")]
        {
            let _ = wv.with_webview(move |platform_webview| {
                use gtk::prelude::*;
                use webkit2gtk::WebViewExt;
                let inner = platform_webview.inner();
                let width = inner.allocated_width();
                let height = inner.allocated_height();
                if width <= 0 || height <= 0 {
                    return;
                }
                let surface = match gdk::cairo::ImageSurface::create(gdk::cairo::Format::ARgb32, width, height) {
                    Ok(s) => s,
                    Err(_) => return,
                };
                let cr = match gdk::cairo::Context::new(&surface) {
                    Ok(c) => c,
                    Err(_) => return,
                };
                inner.draw(&cr);
                drop(cr);

                let pixbuf = match gdk::pixbuf_get_from_surface(&surface, 0, 0, width, height) {
                    Some(p) => p,
                    None => return,
                };
                let clipboard = gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD);
                clipboard.set_image(&pixbuf);

                let script = "(()=>{let t=document.createElement('div');t.textContent='Screen shot copied to clipboard';t.style.cssText='position:fixed;bottom:24px;left:50%;transform:translateX(-50%);background:#1f2937;color:#fff;padding:10px 20px;border-radius:8px;font-family:sans-serif;font-size:14px;box-shadow:0 4px 12px rgba(0,0,0,0.3);z-index:2147483647;pointer-events:none;transition:opacity 0.3s;';document.body.appendChild(t);setTimeout(()=>{t.style.opacity='0';setTimeout(()=>t.remove(),300)},2000)})();";
                inner.evaluate_javascript(script, None, None, None::<&webkit2gtk::gio::Cancellable>, |_| {});
            });
        }
    }
}

#[tauri::command]
pub fn open_devtools(app: AppHandle, tab_id: Option<String>) {
    open_devtools_active_tab(&app, tab_id.as_deref());
}

pub fn toggle_fullscreen_internal(app: &AppHandle) {
    if let Some(main) = app.get_window("main") {
        let next = !main.is_fullscreen().unwrap_or(false);
        IS_FULLSCREEN.store(next, Ordering::SeqCst);
        if next {
            hide_overlay_window(app);
        }
        let _ = main.set_fullscreen(next);
    }
}

pub fn zoom_active_tab(app: &AppHandle, tab_id: Option<&str>, action: &str) {
    if let Some(wv) = get_active_tab_webview(app, tab_id) {
        #[cfg(target_os = "linux")]
        {
            use webkit2gtk::WebViewExt;
            let act = action.to_string();
            let app_clone = app.clone();
            let id_clone = wv.label().to_string();
            let _ = wv.with_webview(move |platform_webview| {
                let inner = platform_webview.inner();
                let current = inner.zoom_level();
                let next = match act.as_str() {
                    "in" => (current + 0.1).min(3.0),
                    "out" => (current - 0.1).max(0.3),
                    "reset" => 1.0,
                    _ => current,
                };
                inner.set_zoom_level(next);
                let zoom_percent = (next * 100.0).round() as i32;

                // Zoom level is kept per-tab and does not override global default_zoom

                if let Some(overlay) = app_clone.get_webview_window("overlay") {
                    let _ = overlay.emit(
                        "tab-zoom-changed",
                        TabZoomPayload {
                            tab_id: id_clone,
                            zoom_percent,
                        },
                    );
                }
            });
        }
    }
}

#[tauri::command]
pub fn set_tab_zoom(app: AppHandle, tab_id: String, zoom_percent: f64) {
    if let Some(wv) = get_active_tab_webview(&app, Some(&tab_id)) {
        #[cfg(target_os = "linux")]
        {
            use webkit2gtk::WebViewExt;
            let level = (zoom_percent / 100.0).clamp(0.3, 3.0);
            let _ = wv.with_webview(move |platform_webview| {
                platform_webview.inner().set_zoom_level(level);
            });
        }
    }
}

fn reload_active_tab_internal(app: &AppHandle, tab_id: Option<&str>, bypass_cache: bool) {
    if let Some(wv) = get_active_tab_webview(app, tab_id) {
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
}

/// Top-level layout-independent keyboard shortcut handler attached to the main GTK window.
/// Uses group-0 Latin keymap lookup + X11 evdev hardware keycodes so shortcuts work identically
/// in English, Hebrew, or any other active X11 keyboard layout.
#[cfg(target_os = "linux")]
pub fn handle_gtk_key_press(app: &AppHandle, event: &gdk::EventKey) -> glib::Propagation {
    use gdk::keys::constants as keys;

    let keyval = event.keyval();
    let hw = event.hardware_keycode();
    let state = event.state();
    let ts = Some(event.time());

    let is_ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
    let is_shift = state.contains(gdk::ModifierType::SHIFT_MASK);
    let is_alt = state.contains(gdk::ModifierType::MOD1_MASK);

    // Resolve the physical key's base Latin keyval (group 0, level 0) for layout independence
    let base_keyval = gdk::Display::default()
        .and_then(|d| gdk::Keymap::for_display(&d))
        .and_then(|km| km.translate_keyboard_state(hw as u32, gdk::ModifierType::empty(), 0))
        .map(|(k, _, _, _)| gdk::keys::Key::from(k));

    let matches = |vals: &[gdk::keys::Key], hw_codes: &[u16]| -> bool {
        vals.contains(&keyval)
            || base_keyval.map_or(false, |bk| vals.contains(&bk))
            || hw_codes.contains(&hw)
    };

    // F1 => Open Help & Daphy Chat window
    if !is_ctrl && !is_shift && !is_alt && keyval == keys::F1 {
        crate::help_chat::open_help_chat_window(app, "tab", None, None, None);
        return glib::Propagation::Stop;
    }

    // F12 / Ctrl + Shift + I => Open Developer Tools (Web Inspector)
    if (!is_ctrl && !is_shift && !is_alt && keyval == keys::F12)
        || (is_ctrl && is_shift && !is_alt && matches(&[keys::i, keys::I], &[31]))
    {
        open_devtools_active_tab(app, None);
        return glib::Propagation::Stop;
    }

    // F11 => Toggle Fullscreen
    if !is_ctrl && !is_shift && !is_alt && keyval == keys::F11 {
        toggle_fullscreen_internal(app);
        return glib::Propagation::Stop;
    }

    // Ctrl + S => Capture screenshot to clipboard and show toast
    if is_ctrl && !is_shift && !is_alt && matches(&[keys::s, keys::S], &[39]) {
        screenshot_active_tab(app, None);
        return glib::Propagation::Stop;
    }

    // Escape => Exit Fullscreen & notify overlay to close drawer or address bar
    if !is_ctrl && !is_shift && !is_alt && keyval == keys::Escape {
        if IS_FULLSCREEN.load(Ordering::SeqCst) {
            toggle_fullscreen_internal(app);
        }
        if let Some(overlay) = app.get_webview_window("overlay") {
            let _ = overlay.emit("escape-key-pressed", ());
        }
        return glib::Propagation::Stop;
    }

    // Alt + Left => Navigate Back
    if is_alt && !is_ctrl && !is_shift && keyval == keys::Left {
        go_back_active_tab(app, None);
        return glib::Propagation::Stop;
    }

    // Alt + Right => Navigate Forward
    if is_alt && !is_ctrl && !is_shift && keyval == keys::Right {
        go_forward_active_tab(app, None);
        return glib::Propagation::Stop;
    }

    // Ctrl + F => Open Find in Page bar
    if is_ctrl && !is_shift && !is_alt && matches(&[keys::f, keys::F], &[41]) {
        show_overlay_url_bar_with_height_and_time(app, 118.0, true, ts);
        if let Some(overlay) = app.get_webview_window("overlay") {
            let _ = overlay.emit("open-find-bar", ());
        }
        return glib::Propagation::Stop;
    }

    // Ctrl + P => Native Print / Save as PDF
    if is_ctrl && !is_shift && !is_alt && matches(&[keys::p, keys::P], &[33]) {
        print_active_tab(app, None);
        return glib::Propagation::Stop;
    }

    // Ctrl + Shift + B / O => Open Bookmarks
    if is_ctrl && is_shift && !is_alt && (matches(&[keys::b, keys::B], &[56]) || matches(&[keys::o, keys::O], &[32])) {
        if let Some(overlay) = app.get_webview_window("overlay") {
            let _ = overlay.emit("open-bookmarks", ());
        }
        return glib::Propagation::Stop;
    }

    // Ctrl + D => Toggle Bookmark for current tab
    if is_ctrl && !is_shift && !is_alt && matches(&[keys::d, keys::D], &[40]) {
        if let Some(overlay) = app.get_webview_window("overlay") {
            let _ = overlay.emit("toggle-bookmark", ());
        }
        return glib::Propagation::Stop;
    }

    // Ctrl + , => Open Settings
    if is_ctrl && !is_shift && !is_alt && matches(&[keys::comma], &[59]) {
        if let Some(overlay) = app.get_webview_window("overlay") {
            let _ = overlay.emit("open-settings", ());
        }
        return glib::Propagation::Stop;
    }

    // Ctrl + H => Open History
    if is_ctrl && !is_shift && !is_alt && matches(&[keys::h, keys::H], &[43]) {
        if let Some(overlay) = app.get_webview_window("overlay") {
            let _ = overlay.emit("open-history", ());
        }
        return glib::Propagation::Stop;
    }

    // Ctrl + W => Close active tab
    if is_ctrl && !is_shift && !is_alt && matches(&[keys::w, keys::W], &[25]) {
        if let Some(overlay) = app.get_webview_window("overlay") {
            let _ = overlay.emit("close-active-tab", ());
        }
        return glib::Propagation::Stop;
    }

    // Ctrl + Alt + T => Reopen most recently closed tab
    if is_ctrl && is_alt && !is_shift && matches(&[keys::t, keys::T], &[28]) {
        if let Some(overlay) = app.get_webview_window("overlay") {
            let _ = overlay.emit("reopen-closed-tab", ());
        }
        return glib::Propagation::Stop;
    }

    // Ctrl + Shift + Tab / Ctrl + Tab => Cycle tabs
    if is_ctrl && !is_alt && (keyval == keys::Tab || keyval == keys::ISO_Left_Tab) {
        let delta: i32 = if is_shift || keyval == keys::ISO_Left_Tab { -1 } else { 1 };
        if let Some(overlay) = app.get_webview_window("overlay") {
            let _ = overlay.emit("cycle-tab", delta);
        }
        return glib::Propagation::Stop;
    }

    // Ctrl + 1..9 => Jump directly to tab by index (1-based for tabs after the first; Ctrl+9 selects last tab)
    if is_ctrl && !is_shift && !is_alt {
        let digit_index: Option<usize> = if matches(&[keys::_1], &[10]) {
            Some(1)
        } else if matches(&[keys::_2], &[11]) {
            Some(2)
        } else if matches(&[keys::_3], &[12]) {
            Some(3)
        } else if matches(&[keys::_4], &[13]) {
            Some(4)
        } else if matches(&[keys::_5], &[14]) {
            Some(5)
        } else if matches(&[keys::_6], &[15]) {
            Some(6)
        } else if matches(&[keys::_7], &[16]) {
            Some(7)
        } else if matches(&[keys::_8], &[17]) {
            Some(8)
        } else if matches(&[keys::_9], &[18]) {
            Some(9)
        } else {
            None
        };
        if let Some(idx) = digit_index {
            if let Some(overlay) = app.get_webview_window("overlay") {
                let _ = overlay.emit("select-tab-index", idx);
            }
            return glib::Propagation::Stop;
        }
    }

    // Ctrl + Super => Jump directly to the first (main) tab
    let is_super = state.contains(gdk::ModifierType::SUPER_MASK);
    if (is_ctrl && (keyval == keys::Super_L || keyval == keys::Super_R))
        || (is_super && (keyval == keys::Control_L || keyval == keys::Control_R))
    {
        if let Some(overlay) = app.get_webview_window("overlay") {
            let _ = overlay.emit("select-tab-index", 0usize);
        }
        return glib::Propagation::Stop;
    }

    // Ctrl + Shift + F5 => Check for binary update and restart if updated
    if is_ctrl && is_shift && !is_alt && keyval == keys::F5 {
        crate::check_and_restart_if_updated(app.clone());
        return glib::Propagation::Stop;
    }

    // Ctrl + Shift + R or Ctrl + F5 => Hard reload (bypass cache)
    if (is_ctrl && is_shift && matches(&[keys::r, keys::R], &[27]))
        || (is_ctrl && !is_shift && !is_alt && keyval == keys::F5)
    {
        reload_active_tab_internal(app, None, true);
        return glib::Propagation::Stop;
    }

    // F5 or Ctrl + R => Normal reload
    if (!is_ctrl && !is_alt && keyval == keys::F5)
        || (is_ctrl && !is_shift && !is_alt && matches(&[keys::r, keys::R], &[27]))
    {
        reload_active_tab_internal(app, None, false);
        return glib::Propagation::Stop;
    }

    // Ctrl + '+' / '=' / Numpad '+' => Zoom In
    if is_ctrl && !is_alt && matches(&[keys::plus, keys::equal, keys::KP_Add], &[21, 86]) {
        zoom_active_tab(app, None, "in");
        return glib::Propagation::Stop;
    }

    // Ctrl + '-' / '_' / Numpad '-' => Zoom Out
    if is_ctrl && !is_alt && matches(&[keys::minus, keys::underscore, keys::KP_Subtract], &[20, 82]) {
        zoom_active_tab(app, None, "out");
        return glib::Propagation::Stop;
    }

    // Ctrl + '0' / Numpad '0' => Reset Zoom to 100%
    if is_ctrl && !is_shift && !is_alt && matches(&[keys::_0, keys::KP_0], &[19, 90]) {
        zoom_active_tab(app, None, "reset");
        return glib::Propagation::Stop;
    }

    // Ctrl + Shift + T => Open Tab Drawer, create a new tab, and focus address bar
    if is_ctrl && is_shift && !is_alt && matches(&[keys::t, keys::T], &[28]) {
        show_overlay_full_with_time(app, ts);
        if let Some(overlay) = app.get_webview_window("overlay") {
            let _ = overlay.emit("new-tab-with-drawer", ());
        }
        return glib::Propagation::Stop;
    }

    // Ctrl + T or Ctrl + \ or Ctrl + Shift + L or Alt + W => Open Vertical Tab Drawer
    if (is_ctrl && !is_shift && !is_alt && matches(&[keys::t, keys::T], &[28]))
        || (is_ctrl && !is_alt && matches(&[keys::backslash, keys::bar], &[51, 94]))
        || (is_ctrl && is_shift && !is_alt && matches(&[keys::l, keys::L], &[46]))
        || (is_alt && !is_ctrl && !is_shift && matches(&[keys::w, keys::W], &[25]))
    {
        show_overlay_drawer_from_shortcut(app, ts);
        return glib::Propagation::Stop;
    }

    // Ctrl + L or Alt + D or Alt + / => Reveal Floating Address Bar & Focus URL Input
    if (is_ctrl && !is_shift && !is_alt && matches(&[keys::l, keys::L], &[46]))
        || (is_alt && !is_ctrl && !is_shift && matches(&[keys::d, keys::D], &[40]))
        || (is_alt && !is_ctrl && !is_shift && matches(&[keys::slash, keys::question], &[61]))
    {
        show_overlay_url_bar_from_shortcut(app, ts);
        return glib::Propagation::Stop;
    }

    // Ctrl + Shift + Delete => Clear browsing data
    if is_ctrl && is_shift && (keyval == keys::Delete || keyval == keys::KP_Delete) {
        let _ = app.emit("clear-browsing-data-request", ());
        return glib::Propagation::Stop;
    }

    // Alt + Letter => Custom tab shortcut (layout-independent via hardware_keycode)
    if is_alt && !is_ctrl && !is_shift {
        let letter: Option<char> = match hw {
            24 => Some('Q'), 25 => Some('W'), 26 => Some('E'), 27 => Some('R'), 28 => Some('T'),
            29 => Some('Y'), 30 => Some('U'), 31 => Some('I'), 32 => Some('O'), 33 => Some('P'),
            38 => Some('A'), 39 => Some('S'), 40 => Some('D'), 41 => Some('F'), 42 => Some('G'),
            43 => Some('H'), 44 => Some('J'), 45 => Some('K'), 46 => Some('L'),
            52 => Some('Z'), 53 => Some('X'), 54 => Some('C'), 55 => Some('V'), 56 => Some('B'),
            57 => Some('N'), 58 => Some('M'),
            _ => keyval.to_unicode().filter(|c| c.is_ascii_alphabetic()).map(|c| c.to_ascii_uppercase()),
        };
        if let Some(ch) = letter {
            let _ = app.emit("tab-shortcut-pressed", ch.to_string());
        }
    }

    glib::Propagation::Proceed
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
            "echo | openssl s_client -connect {} -servername {} 2>/dev/null | openssl x509 -noout -subject -issuer -dates -ext subjectAltName",
            target, host
        ))
        .output();

    let mut valid_subject = String::new();
    let mut valid_issuer = String::new();
    let mut valid_alt_names = Vec::new();
    let mut not_before = String::new();
    let mut not_after = String::new();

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
                } else if let Some(nb) = trimmed.strip_prefix("notBefore=") {
                    not_before = nb.trim().to_string();
                } else if let Some(na) = trimmed.strip_prefix("notAfter=") {
                    not_after = na.trim().to_string();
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

            valid_subject = subject;
            valid_issuer = issuer;
            valid_alt_names = alt_names;
        }
    }

    let validity_details = if !not_before.is_empty() || !not_after.is_empty() {
        format!("Valid from {} until {}", not_before, not_after)
    } else {
        String::new()
    };

    TlsCheckResult {
        is_valid: true,
        error_code: String::new(),
        domain: host,
        certificate_subject: valid_subject,
        certificate_issuer: valid_issuer,
        alt_names: valid_alt_names,
        details: validity_details,
    }
}

#[tauri::command]
pub fn get_user_agent() -> String {
    if let Some(custom) = crate::db::get_setting("user_agent") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    get_default_user_agent()
}

#[tauri::command]
pub fn get_default_user_agent() -> String {
    let version = env!("CARGO_PKG_VERSION");
    format!(
        "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 VectorBrowser/{}",
        version
    )
}

#[tauri::command]
pub async fn set_user_agent(app: tauri::AppHandle, user_agent: String) -> Result<(), String> {
    let trimmed = user_agent.trim().to_string();
    crate::db::set_setting("user_agent", &trimmed)?;

    let effective_ua = if trimmed.is_empty() {
        get_default_user_agent()
    } else {
        trimmed
    };

    #[cfg(target_os = "linux")]
    {
        use webkit2gtk::WebViewExt;
        use webkit2gtk::SettingsExt;

        for (label, webview) in app.webviews() {
            if label != "overlay" {
                let ua_clone = effective_ua.clone();
                let _ = webview.with_webview(move |platform_webview| {
                    let inner = platform_webview.inner();
                    if let Some(settings) = inner.settings() {
                        settings.set_user_agent(Some(&ua_clone));
                    }
                });
            }
        }
    }

    Ok(())
}

#[cfg(target_os = "linux")]
fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(target_os = "linux")]
fn percent_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

#[cfg(target_os = "linux")]
pub(crate) fn build_error_page_html(failing_uri: &str, raw_error: &str, is_pwa: bool) -> String {
    let host = Url::parse(failing_uri)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_string()))
        .unwrap_or_else(|| failing_uri.to_string());

    let err_lower = raw_error.to_lowercase();

    let (heading, subtitle, code, tip) = if err_lower.contains("error resolving")
        || err_lower.contains("name or service not known")
        || err_lower.contains("temporary failure in name resolution")
        || err_lower.contains("no address associated")
        || err_lower.contains("cannot resolve")
    {
        (
            "This site can\u{2019}t be reached",
            format!("Check if there is a typo in <strong>{}</strong>.", escape_html(&host)),
            "ERR_NAME_NOT_RESOLVED",
            "If spelling is correct, make sure your internet connection is active or search the web instead.",
        )
    } else if err_lower.contains("connection refused") || err_lower.contains("could not connect") {
        (
            "This site can\u{2019}t be reached",
            format!("<strong>{}</strong> refused to connect.", escape_html(&host)),
            "ERR_CONNECTION_REFUSED",
            "The server may be offline or not accepting connections right now.",
        )
    } else if err_lower.contains("timed out") || err_lower.contains("timeout") {
        (
            "This site can\u{2019}t be reached",
            format!("<strong>{}</strong> took too long to respond.", escape_html(&host)),
            "ERR_CONNECTION_TIMED_OUT",
            "Check your network connection or try reloading the page in a moment.",
        )
    } else if err_lower.contains("network is unreachable") || err_lower.contains("no route to host") {
        (
            "No internet connection",
            format!("Could not reach <strong>{}</strong> because your device appears to be offline.", escape_html(&host)),
            "ERR_INTERNET_DISCONNECTED",
            "Check your network cables, Wi-Fi, or router connection and try again.",
        )
    } else {
        (
            "This page isn\u{2019}t working",
            format!("Vector Browser could not load <strong>{}</strong>.", escape_html(&host)),
            "ERR_FAILED",
            "Verify the web address and try again.",
        )
    };

    let safe_host = escape_html(&host);
    let hint_html = if is_pwa {
        r#"<p class="hint">Press <kbd>Ctrl</kbd> + <kbd>R</kbd> or <kbd>F5</kbd> to reload.</p>"#
    } else {
        r#"<p class="hint">Press <kbd>Ctrl</kbd> + <kbd>L</kbd> to edit the web address.</p>"#
    };
    let safe_uri = escape_html(failing_uri);
    let safe_raw_err = escape_html(raw_error);
    let search_url = format!(
        "https://duckduckgo.com/?q={}",
        percent_encode_query(&host)
    );

    format!(
        r#"<!DOCTYPE html>
<html lang="en" dir="ltr">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>{safe_host}</title>
<style>
  * {{ box-sizing: border-box; margin: 0; padding: 0; }}
  html, body {{
    width: 100%;
    height: 100%;
    background: #f8fafc;
    color: #0f172a;
    font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Helvetica, Arial, sans-serif;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 24px;
  }}
  .card {{
    width: 100%;
    max-width: 560px;
    background: #ffffff;
    border: 1px solid #e2e8f0;
    border-radius: 16px;
    padding: 36px 36px 32px;
    box-shadow: 0 10px 30px rgba(15, 23, 42, 0.06);
  }}
  .icon-wrap {{
    width: 52px;
    height: 52px;
    border-radius: 12px;
    background: #eff6ff;
    color: #0284c7;
    display: flex;
    align-items: center;
    justify-content: center;
    margin-bottom: 20px;
  }}
  h1 {{
    font-size: 22px;
    font-weight: 600;
    letter-spacing: -0.02em;
    color: #0f172a;
    margin-bottom: 10px;
  }}
  .subtitle {{
    font-size: 15px;
    line-height: 1.55;
    color: #334155;
    margin-bottom: 10px;
    word-break: break-word;
  }}
  .tip {{
    font-size: 13.5px;
    line-height: 1.5;
    color: #64748b;
    margin-bottom: 18px;
  }}
  .error-code {{
    display: inline-block;
    font-family: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
    font-size: 12px;
    font-weight: 600;
    color: #475569;
    background: #f1f5f9;
    border: 1px solid #e2e8f0;
    padding: 4px 10px;
    border-radius: 6px;
    margin-bottom: 24px;
  }}
  .actions {{
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    margin-bottom: 22px;
  }}
  .btn {{
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    padding: 10px 18px;
    border-radius: 8px;
    font-size: 14px;
    font-weight: 500;
    text-decoration: none;
    cursor: pointer;
    transition: background-color 0.15s ease, border-color 0.15s ease;
  }}
  .btn-primary {{
    background: #0284c7;
    color: #ffffff;
    border: 1px solid #0284c7;
  }}
  .btn-primary:hover {{
    background: #0369a1;
    border-color: #0369a1;
  }}
  .btn-secondary {{
    background: #ffffff;
    color: #334155;
    border: 1px solid #cbd5e1;
  }}
  .btn-secondary:hover {{
    background: #f1f5f9;
    border-color: #94a3b8;
  }}
  .hint {{
    font-size: 12.5px;
    color: #64748b;
    margin-bottom: 16px;
  }}
  kbd {{
    display: inline-block;
    padding: 2px 6px;
    font-size: 11px;
    font-family: inherit;
    font-weight: 600;
    color: #334155;
    background: #f8fafc;
    border: 1px solid #cbd5e1;
    border-radius: 4px;
  }}
  details {{
    border-top: 1px solid #f1f5f9;
    padding-top: 12px;
    font-size: 12px;
    color: #64748b;
  }}
  summary {{
    cursor: pointer;
    user-select: none;
    font-weight: 500;
    color: #64748b;
  }}
  .details-body {{
    margin-top: 8px;
    padding: 10px 12px;
    background: #f8fafc;
    border: 1px solid #e2e8f0;
    border-radius: 8px;
    font-family: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
    font-size: 11.5px;
    color: #475569;
    word-break: break-word;
  }}
</style>
</head>
<body>
  <div class="card">
    <div class="icon-wrap">
      <svg width="26" height="26" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
        <circle cx="12" cy="12" r="10"/>
        <line x1="2" y1="12" x2="22" y2="12"/>
        <path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z"/>
      </svg>
    </div>
    <h1>{heading}</h1>
    <p class="subtitle">{subtitle}</p>
    <p class="tip">{tip}</p>
    <div class="error-code">{code}</div>
    <div class="actions">
      <a class="btn btn-primary" href="{safe_uri}">Try Again</a>
      <a class="btn btn-secondary" href="{search_url}">Search on DuckDuckGo</a>
    </div>
    {hint_html}
    <details>
      <summary>Technical details</summary>
      <div class="details-body">{safe_raw_err}</div>
    </details>
  </div>
</body>
</html>"#,
        safe_host = safe_host,
        hint_html = hint_html,
        heading = heading,
        subtitle = subtitle,
        tip = tip,
        code = code,
        safe_uri = safe_uri,
        search_url = search_url,
        safe_raw_err = safe_raw_err
    )
}

static TAB_PROFILES: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, String>>> =
    std::sync::OnceLock::new();

fn tab_profiles() -> &'static std::sync::Mutex<std::collections::HashMap<String, String>> {
    TAB_PROFILES.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn normalize_profile(profile: Option<&str>) -> String {
    match profile.map(str::trim) {
        Some(p) if !p.is_empty() && p != "default" => p.to_string(),
        _ => "default".to_string(),
    }
}

#[tauri::command]
pub fn open_tab(
    app: AppHandle,
    url: String,
    tab_id: Option<String>,
    profile: Option<String>,
    background: Option<bool>,
) -> Result<String, String> {
    let is_background = background.unwrap_or(false);
    let tab_id = tab_id.unwrap_or_else(|| {
        let tab_num = TAB_COUNTER.fetch_add(1, Ordering::SeqCst);
        format!("tab-{}", tab_num)
    });

    let parsed_url = if !url.starts_with("http://")
        && !url.starts_with("https://")
        && !url.starts_with("file://")
    {
        Url::parse(&format!("https://{}", url)).map_err(|e| e.to_string())?
    } else {
        Url::parse(&url).map_err(|e| e.to_string())?
    };

    if let Ok(mut profiles) = tab_profiles().lock() {
        profiles.insert(tab_id.clone(), normalize_profile(profile.as_deref()));
    }

    crate::history::record_visit(parsed_url.as_str(), true);

    let main_window = app.get_window("main").ok_or("Main window not found")?;

    // Initialization script:
    // 1. Auto-recovery for broken Service Workers (504 / FetchEvent errors).
    // 2. Chrome-like viewport scrollbar placement: WebKitGTK moves the root vertical scrollbar
    //    to the left on <html dir="rtl"> pages (causing right-edge repaint artifacts on X11).
    //    Keeping the dir="rtl" attribute while setting html CSS direction to ltr and body to rtl
    //    preserves all RTL layouts/selectors while keeping the scrollbar on the right like Chrome.
    // 3. Password Manager bridge: detects login forms & captures credential submissions for
    //    the native Rust CredentialsStore (origin is always verified in Rust from webview.uri()).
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

            // --- Password Manager Form Detection & Capture Bridge ---
            (function initCredentialBridge() {
                if (window.__vectorCredBridgeInit) return;
                window.__vectorCredBridgeInit = true;

                function postCredMessage(payload) {
                    try {
                        if (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.vectorCredentials) {
                            window.webkit.messageHandlers.vectorCredentials.postMessage(JSON.stringify(payload));
                        }
                    } catch (_e) {}
                }

                function isInputVisible(el) {
                    if (!el || el.disabled || el.type === 'hidden') return false;
                    var style = window.getComputedStyle(el);
                    if (!style || style.display === 'none' || style.visibility === 'hidden' || style.opacity === '0') return false;
                    var rects = el.getClientRects();
                    return !!(rects && rects.length > 0);
                }

                function findVisiblePasswordInputs(root) {
                    var scope = root || document;
                    var list = scope.querySelectorAll('input[type="password"]');
                    var visible = [];
                    for (var i = 0; i < list.length; i++) {
                        if (isInputVisible(list[i])) visible.push(list[i]);
                    }
                    return visible;
                }

                function findUsernameInput(passwordEl) {
                    function searchScope(scope) {
                        var inputs = Array.prototype.slice.call(scope.querySelectorAll('input'));
                        var pwIdx = inputs.indexOf(passwordEl);
                        var candidates = [];
                        for (var i = 0; i < inputs.length; i++) {
                            var inp = inputs[i];
                            if (inp === passwordEl) continue;
                            var t = (inp.type || 'text').toLowerCase();
                            if (t !== 'email' && t !== 'text' && t !== 'tel' && t !== 'username') continue;
                            if (!isInputVisible(inp)) continue;
                            var hint = ((inp.autocomplete || '') + ' ' + (inp.name || '') + ' ' + (inp.id || '') + ' ' + t).toLowerCase();
                            var score = 0;
                            if (t === 'email' || hint.indexOf('email') !== -1) score += 30;
                            if (hint.indexOf('user') !== -1 || hint.indexOf('login') !== -1 || hint.indexOf('account') !== -1) score += 25;
                            if (pwIdx !== -1 && i < pwIdx) score += 20 - Math.min(19, pwIdx - i);
                            candidates.push({ el: inp, score: score });
                        }
                        candidates.sort(function(a, b) { return b.score - a.score; });
                        return candidates.length > 0 ? candidates[0].el : null;
                    }

                    if (passwordEl && passwordEl.form) {
                        var inForm = searchScope(passwordEl.form);
                        if (inForm) return inForm;
                    }
                    return searchScope(document);
                }

                var lastNotifiedPwEl = null;
                var lastFocusNotifyAt = 0;
                var detectTimer = null;

                function checkLoginFormPresence(forceTrigger) {
                    var pwInputs = findVisiblePasswordInputs(document);
                    if (pwInputs.length === 0) {
                        lastNotifiedPwEl = null;
                        return;
                    }
                    var pwEl = pwInputs[0];
                    if (!forceTrigger && pwEl === lastNotifiedPwEl) {
                        return;
                    }
                    lastNotifiedPwEl = pwEl;
                    postCredMessage({
                        type: 'login_form_detected',
                        trigger: forceTrigger ? 'focus' : 'auto'
                    });
                }

                function scheduleLoginCheck() {
                    if (detectTimer) clearTimeout(detectTimer);
                    detectTimer = setTimeout(function() {
                        checkLoginFormPresence(false);
                    }, 300);
                }

                var lastSubmittedKey = '';
                var lastSubmittedAt = 0;

                function captureFromScope(root) {
                    var pwInputs = findVisiblePasswordInputs(root);
                    if (pwInputs.length === 0 && root && root !== document) {
                        pwInputs = findVisiblePasswordInputs(document);
                    }
                    var pwEl = null;
                    for (var i = 0; i < pwInputs.length; i++) {
                        if (pwInputs[i].value && pwInputs[i].value.length > 0) {
                            pwEl = pwInputs[i];
                            break;
                        }
                    }
                    if (!pwEl) return;
                    var userEl = findUsernameInput(pwEl);
                    var username = userEl ? (userEl.value || '').trim() : '';
                    var password = pwEl.value || '';
                    if (!username || !password) return;

                    var now = Date.now();
                    var key = username + '\u0000' + password;
                    if (key === lastSubmittedKey && (now - lastSubmittedAt) < 2000) return;
                    lastSubmittedKey = key;
                    lastSubmittedAt = now;

                    postCredMessage({
                        type: 'form_submit',
                        username: username,
                        password: password
                    });
                }

                document.addEventListener('submit', function(e) {
                    captureFromScope(e.target);
                }, true);

                document.addEventListener('keydown', function(e) {
                    if (e.key === 'Enter' && e.target && e.target.tagName === 'INPUT' && e.target.type === 'password') {
                        captureFromScope(e.target.form || document);
                    }
                }, true);

                document.addEventListener('click', function(e) {
                    var btn = e.target && e.target.closest ? e.target.closest('button, input[type="submit"]') : null;
                    if (!btn) return;
                    var bType = (btn.getAttribute('type') || 'submit').toLowerCase();
                    if (bType === 'submit' || bType === 'button') {
                        captureFromScope(btn.form || document);
                    }
                }, true);

                document.addEventListener('focusin', function(e) {
                    var target = e.target;
                    if (!target || target.tagName !== 'INPUT') return;
                    var pwInputs = findVisiblePasswordInputs(document);
                    if (pwInputs.length === 0) return;
                    var pwEl = pwInputs[0];
                    var userEl = findUsernameInput(pwEl);
                    if (target !== pwEl && target !== userEl) return;
                    if (pwEl.value && pwEl.value.length > 0) return;
                    var now = Date.now();
                    if ((now - lastFocusNotifyAt) < 1500) return;
                    lastFocusNotifyAt = now;
                    checkLoginFormPresence(true);
                }, true);

                window.addEventListener('popstate', scheduleLoginCheck);
                window.addEventListener('hashchange', scheduleLoginCheck);

                if (document.readyState === 'loading') {
                    document.addEventListener('DOMContentLoaded', scheduleLoginCheck);
                } else {
                    scheduleLoginCheck();
                }
                window.addEventListener('load', scheduleLoginCheck);

                if (typeof MutationObserver !== 'undefined') {
                    var attachCredObserver = function() {
                        if (!document.body) return;
                        var credObs = new MutationObserver(scheduleLoginCheck);
                        credObs.observe(document.body, { childList: true, subtree: true });
                    };
                    if (document.body) {
                        attachCredObserver();
                    } else {
                        document.addEventListener('DOMContentLoaded', attachCredObserver);
                    }
                }
            })();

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

    // Hide other existing tab webviews so the newly opened tab is exclusively visible (unless opened in background)
    if !is_background {
        for (label, wv) in app.webviews() {
            if label.starts_with("tab-") && label != tab_id {
                let _ = wv.hide();
            }
        }

        // Mark this tab active and reset window icon BEFORE creating the WebView so early cached favicon events apply cleanly
        set_active_tab_id(Some(tab_id.clone()));
        #[cfg(target_os = "linux")]
        update_main_window_icon(&app, None);
    }

    let inner_size = main_window.inner_size().unwrap_or(tauri::PhysicalSize::new(1280, 800));
    let scale_factor = main_window.scale_factor().unwrap_or(1.0);
    let log_width = inner_size.width as f64 / scale_factor;
    let log_height = inner_size.height as f64 / scale_factor;

    let new_tab_script = r#"
        (function() {
            if (window.__yabNewTabHooked) return;
            window.__yabNewTabHooked = true;
            document.addEventListener('click', function(e) {
                var isCtrlOrMiddle = e.ctrlKey || e.metaKey || e.button === 1;
                var target = e.target;
                while (target && target !== document) {
                    if (target.tagName === 'A' && target.href) {
                        var t = (target.getAttribute('target') || '').trim();
                        var tl = t.toLowerCase();
                        var isNewWindow = t && tl !== '_self' && tl !== '_top' && tl !== '_parent';
                        if (isCtrlOrMiddle || isNewWindow) {
                            e.preventDefault();
                            e.stopPropagation();
                            var bg = isCtrlOrMiddle ? '&background=1' : '';
                            window.location.href = 'yab-new-tab://open?url=' + encodeURIComponent(target.href) + '&target=' + encodeURIComponent(t) + bg;
                            return;
                        }
                    }
                    target = target.parentElement;
                }
            }, true);

            document.addEventListener('auxclick', function(e) {
                if (e.button === 1) {
                    var target = e.target;
                    while (target && target !== document) {
                        if (target.tagName === 'A' && target.href) {
                            e.preventDefault();
                            e.stopPropagation();
                            var t = (target.getAttribute('target') || '').trim();
                            window.location.href = 'yab-new-tab://open?url=' + encodeURIComponent(target.href) + '&target=' + encodeURIComponent(t) + '&background=1';
                            return;
                        }
                        target = target.parentElement;
                    }
                }
            }, true);

            var origOpen = window.open;
            window.open = function(url, targetName, features) {
                if (url) {
                    try {
                        var resolved = new URL(url, window.location.href).href;
                        var t = (typeof targetName === 'string' && targetName.trim()) ? targetName.trim() : '_blank';
                        if (t.toLowerCase() === '_self') {
                            window.location.href = resolved;
                            return window;
                        }
                        var f = (typeof features === 'string') ? features.trim() : '';
                        var isPopup = /(?:^|,)\s*(width|height|innerwidth|innerheight|left|top|screenx|screeny|popup)\s*=/i.test(f)
                            || /(?:^|,)\s*popup\s*(?:,|$)/i.test(f);
                        var navUrl = 'yab-new-tab://open?url=' + encodeURIComponent(resolved) + '&target=' + encodeURIComponent(t);
                        if (isPopup) {
                            navUrl += '&popup=1&features=' + encodeURIComponent(f);
                        }
                        window.location.href = navUrl;
                        return null;
                    } catch (_) {}
                }
                return origOpen ? origOpen.apply(this, arguments) : null;
            };
        })();
    "#;

    #[derive(serde::Serialize, Clone)]
    #[serde(rename_all = "camelCase")]
    struct OpenUrlInNewTabPayload {
        url: String,
        target: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        background: Option<bool>,
    }

    let profile_name = profile
        .as_deref()
        .unwrap_or("default")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect::<String>();

    let mut wv_builder = WebviewBuilder::new(&tab_id, WebviewUrl::External(parsed_url))
        .user_agent(&get_user_agent())
        .initialization_script(auto_recovery_script)
        .initialization_script(new_tab_script)
        .initialization_script(RTL_SHIFT_ARROW_SCRIPT);

    if !profile_name.is_empty() && profile_name != "default" {
        let profile_dir = if let Ok(home) = std::env::var("HOME") {
            std::path::PathBuf::from(home)
                .join(".config")
                .join("yab")
                .join("profiles")
                .join(&profile_name)
        } else {
            crate::db::data_dir().join("profiles").join(&profile_name)
        };
        let _ = std::fs::create_dir_all(&profile_dir);
        wv_builder = wv_builder.data_directory(profile_dir);
    }

    let app_for_new_window = app.clone();
    let app_for_nav = app.clone();
    let tab_webview = main_window
        .add_child(
            wv_builder
                .on_navigation(move |url| {
                    if url.scheme() == "yab-new-tab" {
                        let mut target_url = String::new();
                        let mut target_name = "_blank".to_string();
                        let mut is_popup = false;
                        let mut is_background = false;
                        let mut features_str = String::new();
                        for (k, v) in url.query_pairs() {
                            if k == "url" {
                                target_url = v.into_owned();
                            } else if k == "target" {
                                let t = v.into_owned();
                                if !t.is_empty() {
                                    target_name = t;
                                }
                            } else if k == "popup" && v == "1" {
                                is_popup = true;
                            } else if k == "background" && v == "1" {
                                is_background = true;
                            } else if k == "features" {
                                features_str = v.into_owned();
                            }
                        }
                        if !target_url.is_empty() {
                            if is_popup {
                                if let Ok(parsed_popup_url) = tauri::Url::parse(&target_url) {
                                    let mut width: f64 = 800.0;
                                    let mut height: f64 = 600.0;
                                    let mut left: Option<f64> = None;
                                    let mut top: Option<f64> = None;
                                    for part in features_str.split(',') {
                                        if let Some((k, v)) = part.split_once('=') {
                                            let key = k.trim().to_ascii_lowercase();
                                            if let Ok(val) = v.trim().parse::<f64>() {
                                                match key.as_str() {
                                                    "width" | "innerwidth" => width = val.max(200.0),
                                                    "height" | "innerheight" => height = val.max(150.0),
                                                    "left" | "screenx" => left = Some(val),
                                                    "top" | "screeny" => top = Some(val),
                                                    _ => {}
                                                }
                                            }
                                        }
                                    }
                                    let popup_label = format!(
                                        "popup-{}",
                                        std::time::SystemTime::now()
                                            .duration_since(std::time::UNIX_EPOCH)
                                            .map(|d| d.as_millis())
                                            .unwrap_or(0)
                                    );
                                    let mut builder = tauri::WebviewWindowBuilder::new(
                                        &app_for_nav,
                                        popup_label,
                                        WebviewUrl::External(parsed_popup_url),
                                    )
                                    .inner_size(width, height)
                                    .user_agent(&get_user_agent());
                                    if let (Some(x), Some(y)) = (left, top) {
                                        builder = builder.position(x, y);
                                    }
                                    let _ = builder.build();
                                }
                            } else if let Some(overlay) = app_for_nav.get_webview_window("overlay") {
                                let _ = overlay.emit(
                                    "open-url-in-new-tab",
                                    OpenUrlInNewTabPayload {
                                        url: target_url,
                                        target: target_name,
                                        background: if is_background { Some(true) } else { None },
                                    },
                                );
                            }
                        }
                        return false;
                    }
                    true
                })
                .on_new_window(move |url, _features| {
                    eprintln!("[YAB] on_new_window: {}", url);
                    if let Some(overlay) = app_for_new_window.get_webview_window("overlay") {
                        let _ = overlay.emit("open-url-in-new-tab", url.to_string());
                    }
                    tauri::webview::NewWindowResponse::Deny
                })
                .auto_resize(),
            tauri::LogicalPosition::new(0.0, 0.0),
            tauri::LogicalSize::new(log_width, log_height),
        )
        .map_err(|e| e.to_string())?;

    #[cfg(target_os = "linux")]
    {
        use gtk::prelude::*;

        #[derive(serde::Serialize, Clone)]
        #[serde(rename_all = "camelCase")]
        struct TabTitlePayload {
            tab_id: String,
            title: String,
        }

        #[derive(serde::Serialize, Clone)]
        #[serde(rename_all = "camelCase")]
        struct TabUrlPayload {
            tab_id: String,
            url: String,
        }

        #[derive(serde::Serialize, Clone)]
        #[serde(rename_all = "camelCase")]
        struct TabLoadingPayload {
            tab_id: String,
            is_loading: bool,
        }

        #[derive(serde::Serialize, Clone)]
        #[serde(rename_all = "camelCase")]
        struct SaveCredentialPromptPayload {
            tab_id: String,
            origin: String,
            host: String,
            username: String,
            password: String,
        }

        #[derive(serde::Serialize, Clone)]
        #[serde(rename_all = "camelCase")]
        struct AutofillAvailablePayload {
            tab_id: String,
            origin: String,
            host: String,
            accounts: Vec<crate::credentials::CredentialSummary>,
        }

        #[derive(serde::Deserialize)]
        struct WebCredentialMessage {
            #[serde(rename = "type")]
            msg_type: String,
            username: Option<String>,
            password: Option<String>,
            #[allow(dead_code)]
            trigger: Option<String>,
        }

        let app_handle = app.clone();
        let tab_id_for_wv = tab_id.clone();
        let _ = tab_webview.with_webview(move |platform_webview| {
            use webkit2gtk::{UserContentManagerExt, WebContextExt};

            let wv = platform_webview.inner();

            // Ensure WebKitGTK's built-in FaviconDatabase is enabled for this WebView's context
            if !FAVICON_DB_INIT.swap(true, Ordering::SeqCst) {
                if let Some(ctx) = wv.context() {
                    ctx.set_favicon_database_directory(None);
                    crate::webpush::register_webpush_uri_scheme(&ctx, app_handle.clone());
                }
            }

            // Enable WebKitGTK developer extras (Web Inspector + "Inspect Element" context menu item)
            // and configure standard modern browser User-Agent (includes Chrome token so PWAs don't misidentify as Safari/iOS)
            {
                use webkit2gtk::{SettingsExt, WebViewExt};
                if let Some(settings) = WebViewExt::settings(&wv) {
                    settings.set_enable_developer_extras(true);
                    let ua = get_user_agent();
                    settings.set_user_agent(Some(&ua));
                }
                // Apply persisted default zoom level across restarts
                if let Ok(saved_settings) = crate::settings::get_settings() {
                    if (saved_settings.default_zoom - 1.0).abs() > f64::EPSILON && saved_settings.default_zoom > 0.1 {
                        wv.set_zoom_level(saved_settings.default_zoom);
                    }
                }
            }

            #[cfg(target_os = "linux")]
            {
                let adblock = crate::adblock::AdBlockManager::new();
                adblock.apply_to_webview(&wv);
            }

            // Enforce LTR text direction so the vertical scrollbar stays strictly on the right side
            wv.set_direction(gtk::TextDirection::Ltr);
            if let Some(parent) = wv.parent() {
                parent.set_direction(gtk::TextDirection::Ltr);
            }

            if let Some(mgr) = wv.website_data_manager() {
                mgr.set_tls_errors_policy(webkit2gtk::TLSErrorsPolicy::Ignore);
                if !COOKIE_STORAGE_INIT.swap(true, Ordering::SeqCst) {
                    configure_persistent_cookies(&mgr);
                }
            }
            wv.connect_load_failed_with_tls_errors(|_wv, _failing_uri, _certificate, _errors| {
                true
            });

            // Connect WebView login form / credential capture bridge (origin verified in Rust)
            if let Some(ucm) = wv.user_content_manager() {
                ucm.register_script_message_handler("vectorCredentials");
                let app_for_cred = app_handle.clone();
                let id_for_cred = tab_id_for_wv.clone();
                let wv_weak = wv.downgrade();
                ucm.connect_script_message_received(
                    Some("vectorCredentials"),
                    move |_ucm, js_result| {
                        use crate::credentials::CredentialsStore;

                        let Some(wv_ref) = wv_weak.upgrade() else {
                            return;
                        };
                        let Some(uri_gstr) = wv_ref.uri() else {
                            return;
                        };
                        let uri_str = uri_gstr.to_string();
                        let Some(origin) = crate::credentials::extract_origin(&uri_str) else {
                            return;
                        };
                        let host = Url::parse(&uri_str)
                            .ok()
                            .and_then(|u| u.host_str().map(|h| h.to_string()))
                            .unwrap_or_else(|| origin.clone());

                        let raw_json = js_result
                            .js_value()
                            .map(|v| v.to_string())
                            .unwrap_or_default();

                        let Ok(msg) = serde_json::from_str::<WebCredentialMessage>(&raw_json) else {
                            return;
                        };

                        let store = crate::credentials::HybridCredentialsStore::new();
                        match msg.msg_type.as_str() {
                            "form_submit" => {
                                let username = msg.username.unwrap_or_default().trim().to_string();
                                let password = msg.password.unwrap_or_default();
                                if username.is_empty() || password.is_empty() {
                                    return;
                                }
                                if store.has_exact_credential(&origin, &username, &password) {
                                    return;
                                }
                                show_overlay_url_bar_with_height(&app_for_cred, 210.0, false);
                                if let Some(overlay) = app_for_cred.get_webview_window("overlay") {
                                    let _ = overlay.emit(
                                        "prompt-save-credential",
                                        SaveCredentialPromptPayload {
                                            tab_id: id_for_cred.clone(),
                                            origin,
                                            host,
                                            username,
                                            password,
                                        },
                                    );
                                }
                            }
                            "login_form_detected" => {
                                if !is_active_tab(&id_for_cred) {
                                    return;
                                }
                                let Ok(saved_list) = store.get_all_for_origin(&origin) else {
                                    return;
                                };
                                if saved_list.is_empty() {
                                    return;
                                }

                                if saved_list.len() == 1 {
                                    // Chrome-like behavior: single saved account -> auto-fill empty fields immediately
                                    let cred = &saved_list[0];
                                    if let (Some(tauri_wv), Ok(script)) = (
                                        app_for_cred.get_webview(&id_for_cred),
                                        build_autofill_script(&cred.username, &cred.password, true, false),
                                    ) {
                                        let _ = tauri_wv.eval(&script);
                                    }
                                } else {
                                    // Multiple saved accounts -> show account picker card
                                    let accounts: Vec<crate::credentials::CredentialSummary> =
                                        saved_list
                                            .into_iter()
                                            .map(|c| crate::credentials::CredentialSummary {
                                                origin: c.origin,
                                                username: c.username,
                                                backend: c.backend,
                                            })
                                            .collect();
                                    let h = (140.0 + (accounts.len().min(3) as f64) * 44.0)
                                        .min(280.0);
                                    show_overlay_url_bar_with_height(&app_for_cred, h, false);
                                    if let Some(overlay) =
                                        app_for_cred.get_webview_window("overlay")
                                    {
                                        let _ = overlay.emit(
                                            "autofill-available",
                                            AutofillAvailablePayload {
                                                tab_id: id_for_cred.clone(),
                                                origin,
                                                host,
                                                accounts,
                                            },
                                        );
                                    }
                                }
                            }
                            _ => {}
                        }
                    },
                );

                // PWA install bridge
                let app_for_pwa = app_handle.clone();
                ucm.register_script_message_handler("vectorPwa");
                ucm.connect_script_message_received(
                    Some("vectorPwa"),
                    move |_manager, js_result| {
                        let raw = js_result
                            .js_value()
                            .map(|v| v.to_string())
                            .unwrap_or_default();
                        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                            let action = val.get("action").and_then(|a| a.as_str()).unwrap_or("");
                            if action == "log" {
                                if let Some(msg) = val.get("message").and_then(|m| m.as_str()) {
                                    println!("[PWA Debug Webview] {}", msg);
                                }
                            } else if action == "install" {
                                let name = val.get("name").and_then(|n| n.as_str()).unwrap_or("Web App");
                                let url = val.get("url").and_then(|u| u.as_str()).unwrap_or("");
                                let icon = val.get("icon_url").and_then(|i| i.as_str());
                                println!("[PWA Debug] Received install request for '{}' ({})", name, url);
                                let _ = crate::pwa::install_pwa_internal(name, url, icon);
                                
                                // Open the PWA standalone window immediately upon installation
                                let app = app_for_pwa.clone();
                                let target_url = url.to_string();
                                let app_name = name.to_string();
                                tauri::async_runtime::spawn(async move {
                                    let _ = crate::pwa::open_pwa_window(&app, &target_url, Some(&app_name), false, None);
                                });
                            }
                        } else {
                            println!("[PWA Debug] Non-JSON message received: {}", raw);
                        }
                    },
                );

                use webkit2gtk::{UserContentInjectedFrames, UserScript, UserScriptInjectionTime};
                let pwa_script = UserScript::new(
                    crate::pwa::PWA_INJECTION_SCRIPT,
                    UserContentInjectedFrames::AllFrames,
                    UserScriptInjectionTime::Start,
                    &[],
                    &[],
                );
                ucm.add_script(&pwa_script);
                let webpush_script = UserScript::new(
                    crate::webpush::WEBPUSH_POLYFILL_SCRIPT,
                    UserContentInjectedFrames::AllFrames,
                    UserScriptInjectionTime::Start,
                    &[],
                    &[],
                );
                ucm.add_script(&webpush_script);
                crate::webpush::setup_webpush_bridge(&ucm, app_handle.clone(), wv.clone());
                crate::pwa::setup_clipboard_bridge(&ucm, Some(&wv));
                crate::pwa::setup_editor_shortcuts(&ucm);

                ucm.register_script_message_handler("vectorFavicon");
                let app_for_dom_fav = app_handle.clone();
                let id_for_dom_fav = tab_id_for_wv.clone();
                ucm.connect_script_message_received(Some("vectorFavicon"), move |_ucm, msg| {
                    if let Some(val) = msg.js_value() {
                        let fav_url = val.to_string();
                        if !fav_url.is_empty() && fav_url != "undefined" && fav_url != "null" {
                            if let Some(overlay) = app_for_dom_fav.get_webview_window("overlay") {
                                let _ = overlay.emit(
                                    "tab-favicon-changed",
                                    TabFaviconPayload {
                                        tab_id: id_for_dom_fav.clone(),
                                        favicon: fav_url.clone(),
                                    },
                                );
                            }
                            if is_active_tab(&id_for_dom_fav)
                                && (fav_url.starts_with("http://") || fav_url.starts_with("https://"))
                            {
                                let app_for_icon = app_for_dom_fav.clone();
                                let id_for_icon = id_for_dom_fav.clone();
                                let url_for_icon = fav_url;
                                tauri::async_runtime::spawn(async move {
                                    if let Ok(resp) = reqwest::get(&url_for_icon).await {
                                        if resp.status().is_success() {
                                            if let Ok(bytes) = resp.bytes().await {
                                                if let Ok(mut cache) = TAB_FAVICON_BYTES.lock() {
                                                    cache.insert(id_for_icon.clone(), bytes.to_vec());
                                                }
                                                let app_main = app_for_icon.clone();
                                                let _ = app_for_icon.run_on_main_thread(move || {
                                                    if !is_active_tab(&id_for_icon) {
                                                        return;
                                                    }
                                                    use gdk::gdk_pixbuf::prelude::PixbufLoaderExt;
                                                    let loader = gdk::gdk_pixbuf::PixbufLoader::new();
                                                    if loader.write(&bytes).is_ok() && loader.close().is_ok() {
                                                        if let Some(pb) = loader.pixbuf() {
                                                            update_main_window_icon(&app_main, Some(&pb));
                                                        }
                                                    }
                                                });
                                            }
                                        }
                                    }
                                });
                            }
                        }
                    }
                });
            }

            // Sync webpage favicon to both the Angular tab drawer and the OS window icon
            let app_for_favicon = app_handle.clone();
            let id_for_favicon = tab_id_for_wv.clone();
            wv.connect_favicon_notify(move |webview| {
                sync_webview_favicon(&app_for_favicon, &id_for_favicon, webview);
            });
            // Also check immediately in case a cached favicon is already present
            sync_webview_favicon(&app_handle, &tab_id_for_wv, &wv);

            // Sync real webpage <title> to the tab list in Angular and the OS window title
            let app_for_title = app_handle.clone();
            let id_for_title = tab_id_for_wv.clone();
            wv.connect_title_notify(move |webview| {
                if let Some(title) = webview.title() {
                    let t = title.to_string();
                    if !t.trim().is_empty() {
                        if let Some(uri) = webview.uri() {
                            crate::history::update_history_title(&uri.to_string(), &t);
                        }
                        if is_active_tab(&id_for_title) {
                            update_main_window_title(&app_for_title, Some(&t));
                        }
                        if let Some(overlay) = app_for_title.get_webview_window("overlay") {
                            let _ = overlay.emit(
                                "tab-title-changed",
                                TabTitlePayload {
                                    tab_id: id_for_title.clone(),
                                    title: t,
                                },
                            );
                        }
                    }
                }
            });

            // Sync current webpage URL (including redirects and in-page link clicks) to Angular
            let app_for_uri = app_handle.clone();
            let id_for_uri = tab_id_for_wv.clone();
            wv.connect_uri_notify(move |webview| {
                emit_nav_state(&app_for_uri, &id_for_uri, webview);
                if let Some(uri) = webview.uri() {
                    let u = uri.to_string();
                    if !u.trim().is_empty() {
                        crate::history::record_visit(&u, false);
                        if let Some(overlay) = app_for_uri.get_webview_window("overlay") {
                            let _ = overlay.emit(
                                "tab-url-changed",
                                TabUrlPayload {
                                    tab_id: id_for_uri.clone(),
                                    url: u,
                                },
                            );
                        }
                    }
                }
            });

            // Add up to 7 non-active open tabs below Inspect Element in regular tab context menu
            let app_for_ctx = app_handle.clone();
            wv.connect_context_menu(move |_webview, context_menu, _event, _hit_test| {
                use webkit2gtk::{ContextMenuExt, ContextMenuItem};
                let active_id = ACTIVE_TAB_ID.lock().ok().and_then(|g| g.clone());
                let mut tabs: Vec<(String, String)> = app_for_ctx
                    .webviews()
                    .into_iter()
                    .filter(|(k, _)| k.starts_with("tab-") && active_id.as_deref() != Some(k.as_str()))
                    .map(|(label, wv)| {
                        let url = wv.url().map(|u| u.to_string()).unwrap_or_default();
                        let title_arc = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
                        let title_clone = title_arc.clone();
                        let _ = wv.with_webview(move |platform_wv| {
                            use webkit2gtk::WebViewExt;
                            if let Some(t) = platform_wv.inner().title() {
                                let s = t.to_string();
                                if !s.is_empty() {
                                    if let Ok(mut g) = title_clone.lock() {
                                        *g = Some(s);
                                    }
                                }
                            }
                        });
                        let title = title_arc
                            .lock()
                            .ok()
                            .and_then(|g| g.clone())
                            .unwrap_or(url);
                        (label, title)
                    })
                    .collect();
                tabs.sort_by(|a, b| a.0.cmp(&b.0));
                if !tabs.is_empty() {
                    context_menu.append(&ContextMenuItem::new_separator());
                    for (idx, (tid, title)) in tabs.into_iter().take(7).enumerate() {
                        let label: String = title.chars().take(42).collect();
                        let action_name = format!("ctx-switch-tab-{}", idx);
                        let action = webkit2gtk::gio::SimpleAction::new(&action_name, None);
                        let app_clone = app_for_ctx.clone();
                        let tid_clone = tid.clone();
                        action.connect_activate(move |_, _| {
                            let _ = switch_tab(app_clone.clone(), tid_clone.clone());
                        });
                        context_menu.append(&ContextMenuItem::from_gaction(&action, &label, None));
                    }
                }
                false
            });

            // Sync page loading state so the tab spinner stops once Finished
            let app_for_load = app_handle.clone();
            let id_for_load = tab_id_for_wv.clone();
            wv.connect_load_changed(move |webview, load_event| {
                emit_nav_state(&app_for_load, &id_for_load, webview);
                let is_loading = !matches!(load_event, webkit2gtk::LoadEvent::Finished);
                if let Some(overlay) = app_for_load.get_webview_window("overlay") {
                    let _ = overlay.emit(
                        "tab-loading-changed",
                        TabLoadingPayload {
                            tab_id: id_for_load.clone(),
                            is_loading,
                        },
                    );
                    if !is_loading {
                        if let Some(title) = webview.title() {
                            let t = title.to_string();
                            if !t.trim().is_empty() {
                                if let Some(uri) = webview.uri() {
                                    crate::history::update_history_title(&uri.to_string(), &t);
                                }
                                if is_active_tab(&id_for_load) {
                                    update_main_window_title(&app_for_load, Some(&t));
                                }
                                let _ = overlay.emit(
                                    "tab-title-changed",
                                    TabTitlePayload {
                                        tab_id: id_for_load.clone(),
                                        title: t,
                                    },
                                );
                            }
                        }
                        sync_webview_favicon(&app_for_load, &id_for_load, webview);
                        let app_for_fav_retry = app_for_load.clone();
                        let id_for_fav_retry = id_for_load.clone();
                        let wv_for_fav_retry = webview.clone();
                        glib::timeout_add_local_once(std::time::Duration::from_millis(500), move || {
                            sync_webview_favicon(&app_for_fav_retry, &id_for_fav_retry, &wv_for_fav_retry);
                        });

                        // Inject PWA detection and beforeinstallprompt event bridge
                        if let Some(twv) = app_for_load.get_webview(&id_for_load) {
                            let _ = twv.eval(crate::pwa::PWA_INJECTION_SCRIPT);
                            let _ = twv.eval(
                                r#"(function(){
                                    try {
                                        var el = document.querySelector('link[rel~="icon"], link[rel="shortcut icon"], link[rel="apple-touch-icon"]');
                                        var href = el && el.href ? el.href : (location.protocol.indexOf('http') === 0 ? new URL('/favicon.ico', location.origin).href : '');
                                        if (href && window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.vectorFavicon) {
                                            window.webkit.messageHandlers.vectorFavicon.postMessage(href);
                                        }
                                    } catch(e) {}
                                })();"#,
                            );
                        }
                    }
                }
            });

            // Sync Find in Page match counts from WebKitGTK's FindController
            #[derive(serde::Serialize, Clone)]
            #[serde(rename_all = "camelCase")]
            struct FindMatchesPayload {
                tab_id: String,
                match_count: u32,
            }
            if let Some(fc) = wv.find_controller() {
                use webkit2gtk::FindControllerExt;

                let app_for_find = app_handle.clone();
                let id_for_find = tab_id_for_wv.clone();
                fc.connect_counted_matches(move |_fc, count| {
                    if let Some(overlay) = app_for_find.get_webview_window("overlay") {
                        let _ = overlay.emit(
                            "find-matches-updated",
                            FindMatchesPayload {
                                tab_id: id_for_find.clone(),
                                match_count: count,
                            },
                        );
                    }
                });

                let app_for_fail_find = app_handle.clone();
                let id_for_fail_find = tab_id_for_wv.clone();
                fc.connect_failed_to_find_text(move |_fc| {
                    if let Some(overlay) = app_for_fail_find.get_webview_window("overlay") {
                        let _ = overlay.emit(
                            "find-matches-updated",
                            FindMatchesPayload {
                                tab_id: id_for_fail_find.clone(),
                                match_count: 0,
                            },
                        );
                    }
                });
            }

            // Site Permissions (camera, mic, geolocation, notifications, etc.)
            let app_for_perm = app_handle.clone();
            wv.connect_permission_request(move |webview, request| {
                use webkit2gtk::{PermissionRequestExt, UserMediaPermissionRequestExt};
                use glib::object::Cast;

                let perm_type = if request.is::<webkit2gtk::GeolocationPermissionRequest>() {
                    "geolocation"
                } else if request.is::<webkit2gtk::NotificationPermissionRequest>() {
                    "notifications"
                } else if request.is::<webkit2gtk::UserMediaPermissionRequest>() {
                    if let Some(um) = request.downcast_ref::<webkit2gtk::UserMediaPermissionRequest>() {
                        if um.is_for_audio_device() && um.is_for_video_device() {
                            "camera_and_microphone"
                        } else if um.is_for_video_device() {
                            "camera"
                        } else {
                            "microphone"
                        }
                    } else {
                        "media"
                    }
                } else {
                    "site_permission"
                };

                let uri = webview.uri().map(|u| u.to_string()).unwrap_or_default();
                let origin = Url::parse(&uri)
                    .ok()
                    .and_then(|u| {
                        let scheme = u.scheme();
                        let host = u.host_str()?;
                        Some(match u.port() {
                            Some(p) => format!("{}://{}:{}", scheme, host, p),
                            None => format!("{}://{}", scheme, host),
                        })
                    })
                    .unwrap_or_else(|| uri.clone());

                // Check saved permission in browser.db
                let saved: Option<String> = crate::db::with_db(|conn| {
                    let mut stmt = conn
                        .prepare("SELECT decision FROM site_permissions WHERE origin = ?1 AND permission_type = ?2")
                        .map_err(|e| e.to_string())?;
                    let mut rows = stmt.query(rusqlite::params![origin, perm_type]).map_err(|e| e.to_string())?;
                    if let Some(row) = rows.next().map_err(|e| e.to_string())? {
                        Ok(Some(row.get::<_, String>(0).map_err(|e| e.to_string())?))
                    } else {
                        Ok(None)
                    }
                }).unwrap_or(None);

                if let Some(decision) = saved {
                    if decision == "allow" {
                        request.allow();
                    } else {
                        request.deny();
                    }
                    return true;
                }

                let req_id = format!("perm-{}", std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0));

                PENDING_PERMISSIONS.with(|cell| {
                    cell.borrow_mut().insert(req_id.clone(), (request.clone(), origin.clone(), perm_type.to_string()));
                });

                if let Some(overlay) = app_for_perm.get_webview_window("overlay") {
                    let _ = overlay.emit("permission-request", serde_json::json!({
                        "requestId": req_id,
                        "origin": origin,
                        "permissionType": perm_type
                    }));
                }
                true
            });

            // Audio playing indicator per tab
            let app_for_audio = app_handle.clone();
            let id_for_audio = tab_id_for_wv.clone();
            wv.connect_is_playing_audio_notify(move |webview| {
                let is_playing = webview.is_playing_audio();
                if let Some(overlay) = app_for_audio.get_webview_window("overlay") {
                    let _ = overlay.emit("tab-audio-changed", serde_json::json!({
                        "tabId": id_for_audio,
                        "isPlaying": is_playing
                    }));
                }
            });

            // HTML5 Web Notifications support (Gmail, Facebook, etc.)
            let app_for_notif = app_handle.clone();
            let id_for_notif = tab_id_for_wv.clone();
            wv.connect_show_notification(move |wv_inner, notification| {
                use webkit2gtk::NotificationExt;

                let title = notification.title().map(|s| s.to_string()).unwrap_or_else(|| "Vector Browser".to_string());
                let body = notification.body().map(|s| s.to_string()).unwrap_or_default();

                // Determine best notification icon: site favicon if available, otherwise app icon
                let mut icon_path = "yab".to_string();
                if let Some((pixbuf, _)) = extract_favicon_from_webview(wv_inner) {
                    let tmp_icon = format!("/tmp/yab_notif_{}.png", id_for_notif);
                    if pixbuf.savev(&tmp_icon, "png", &[]).is_ok() {
                        icon_path = tmp_icon;
                    }
                } else if !std::path::Path::new("/usr/share/icons/hicolor/128x128/apps/yab.png").exists() {
                    // In local dev mode fallback to local yab icon if yab is not yet installed system-wide
                    let local_icon = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("icons/128x128.png");
                    if local_icon.exists() {
                        icon_path = local_icon.to_string_lossy().to_string();
                    }
                }

                // Send desktop notification to Linux desktop manager (MATE / libnotify / DBus)
                let _ = std::process::Command::new("notify-send")
                    .arg("-a")
                    .arg("Vector Browser")
                    .arg("-t")
                    .arg("7000")
                    .arg("-i")
                    .arg(&icon_path)
                    .arg(&title)
                    .arg(&body)
                    .spawn();

                // Focus window & switch to tab when notification is clicked
                let app_for_click = app_for_notif.clone();
                let tab_id_click = id_for_notif.clone();
                notification.connect_clicked(move |_notif| {
                    if let Some(main) = app_for_click.get_window("main") {
                        let _ = main.unminimize();
                        let _ = main.set_focus();
                    }
                    if let Some(overlay) = app_for_click.get_webview_window("overlay") {
                        let _ = overlay.emit("switch-tab-request", serde_json::json!({ "tabId": tab_id_click }));
                    }
                });

                if let Some(overlay) = app_for_notif.get_webview_window("overlay") {
                    let _ = overlay.emit("desktop-notification", serde_json::json!({
                        "tabId": id_for_notif,
                        "title": title,
                        "body": body
                    }));
                }

                true
            });

            // HTML5 Fullscreen video support (YouTube, Vimeo, etc.)
            let app_for_enter_fs = app_handle.clone();
            wv.connect_enter_fullscreen(move |_wv| {
                IS_FULLSCREEN.store(true, Ordering::SeqCst);
                hide_overlay_window(&app_for_enter_fs);
                if let Some(main) = app_for_enter_fs.get_window("main") {
                    let _ = main.set_fullscreen(true);
                }
                false
            });
            let app_for_leave_fs = app_handle.clone();
            wv.connect_leave_fullscreen(move |_wv| {
                IS_FULLSCREEN.store(false, Ordering::SeqCst);
                if let Some(main) = app_for_leave_fs.get_window("main") {
                    let _ = main.set_fullscreen(false);
                }
                false
            });

            // Link Hover Preview status pill (Shadow-DOM isolated, pointer-events: none)
            {
                let last_href = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
                let app_for_hover = app_handle.clone();
                let id_for_hover = tab_id_for_wv.clone();
                wv.connect_mouse_target_changed(move |_wv, hit_test_result, _modifiers| {
                    use webkit2gtk::HitTestResultExt;
                    let next_href = if hit_test_result.context_is_link() {
                        hit_test_result
                            .link_uri()
                            .map(|u| u.to_string())
                            .unwrap_or_default()
                    } else {
                        String::new()
                    };

                    if *last_href.borrow() == next_href {
                        return;
                    }
                    *last_href.borrow_mut() = next_href.clone();

                    if let (Some(tauri_wv), Ok(href_json)) = (
                        app_for_hover.get_webview(&id_for_hover),
                        serde_json::to_string(&next_href),
                    ) {
                        let script = format!(
                            r#"(function(){{
                                var url = {href_json};
                                var root = document.documentElement;
                                if (!root) return;
                                var host = document.getElementById('__vector_link_preview_host');
                                if (!url) {{
                                    if (host && host.__vectorPill) host.__vectorPill.style.display = 'none';
                                    return;
                                }}
                                if (!host) {{
                                    host = document.createElement('div');
                                    host.id = '__vector_link_preview_host';
                                    host.style.cssText = 'all:initial;position:fixed;left:6px;bottom:6px;z-index:2147483647;pointer-events:none;';
                                    var shadow = host.attachShadow({{ mode: 'closed' }});
                                    var pill = document.createElement('div');
                                    pill.style.cssText = 'display:none;max-width:58vw;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;background:rgba(15,23,42,0.9);color:#f8fafc;font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,sans-serif;font-size:11.5px;line-height:1.4;padding:3px 9px;border-radius:6px;box-shadow:0 2px 8px rgba(0,0,0,0.22);border:1px solid rgba(255,255,255,0.1);direction:ltr;text-align:left;';
                                    shadow.appendChild(pill);
                                    host.__vectorPill = pill;
                                    root.appendChild(host);
                                }}
                                if (host.__vectorPill) {{
                                    host.__vectorPill.textContent = url;
                                    host.__vectorPill.style.display = 'block';
                                }}
                            }})();"#,
                            href_json = href_json
                        );
                        let _ = tauri_wv.eval(&script);
                    }
                });
            }

            // Mouse side buttons (X11 Button 8 = Back, Button 9 = Forward)
            wv.add_events(gdk::EventMask::BUTTON_PRESS_MASK);
            let app_for_btn = app_handle.clone();
            let id_for_btn = tab_id_for_wv.clone();
            wv.connect_button_press_event(move |webview, event| {
                match event.button() {
                    8 => {
                        if webview.can_go_back() {
                            webview.go_back();
                            emit_nav_state(&app_for_btn, &id_for_btn, webview);
                        }
                        glib::Propagation::Stop
                    }
                    9 => {
                        if webview.can_go_forward() {
                            webview.go_forward();
                            emit_nav_state(&app_for_btn, &id_for_btn, webview);
                        }
                        glib::Propagation::Stop
                    }
                    _ => glib::Propagation::Proceed,
                }
            });

            // Route key press events from within the webview to handle_gtk_key_press (e.g. Ctrl+S screenshot, F12, F11)
            let app_for_key = app_handle.clone();
            wv.connect_key_press_event(move |_webview, event| {
                handle_gtk_key_press(&app_for_key, event)
            });

            // Stop spinner and render a friendly error page when navigation fails
            let app_for_fail = app_handle.clone();
            let id_for_fail = tab_id_for_wv.clone();
            wv.connect_load_failed(move |webview, _load_event, failing_uri, error| {
                if let Some(overlay) = app_for_fail.get_webview_window("overlay") {
                    let _ = overlay.emit(
                        "tab-loading-changed",
                        TabLoadingPayload {
                            tab_id: id_for_fail.clone(),
                            is_loading: false,
                        },
                    );
                }

                let raw_err = error.message().to_string();
                let err_lower = raw_err.to_lowercase();

                // Ignore benign cancellations caused by redirects, downloads, or rapid navigation
                if err_lower.contains("cancelled")
                    || err_lower.contains("interrupted by policy change")
                    || err_lower.contains("frame load interrupted")
                    || err_lower.contains("plugin will handle load")
                {
                    return false;
                }

                let html = build_error_page_html(failing_uri, &raw_err, false);
                webview.load_alternate_html(&html, failing_uri, None);
                true
            });

            // Visible cue on the left side (8px visual cue for tab drawer)
            let style_context = wv.style_context();
            let css_provider = gtk::CssProvider::new();
            let _ = css_provider.load_from_data(b"webview { border-left: 8px solid rgba(80, 120, 200, 0.55); }");
            style_context.add_provider(&css_provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);

            // Listen for mouse hover in left edge (tab drawer: 12px dwell > 200ms or click),
            // top-left corner (drawer + URL bar) or top edge (URL bar only)
            wv.add_events(
                gdk::EventMask::POINTER_MOTION_MASK
                    | gdk::EventMask::LEAVE_NOTIFY_MASK
                    | gdk::EventMask::BUTTON_PRESS_MASK,
            );

            let left_edge_timer_id: std::rc::Rc<std::cell::RefCell<Option<glib::SourceId>>> =
                std::rc::Rc::new(std::cell::RefCell::new(None));

            let app_for_motion = app_handle.clone();
            let timer_for_motion = left_edge_timer_id.clone();
            wv.connect_motion_notify_event(move |_wv, event| {
                let (x, y) = event.position();
                if x <= 12.0 {
                    if timer_for_motion.borrow().is_none() {
                        let app_for_timer = app_for_motion.clone();
                        let timer_holder = timer_for_motion.clone();
                        let event_time = event.time();
                        let source_id = glib::timeout_add_local(
                            std::time::Duration::from_millis(200),
                            move || {
                                *timer_holder.borrow_mut() = None;
                                show_overlay_drawer_from_hover(&app_for_timer, Some(event_time));
                                glib::ControlFlow::Break
                            },
                        );
                        *timer_for_motion.borrow_mut() = Some(source_id);
                    }
                } else {
                    if let Some(source_id) = timer_for_motion.borrow_mut().take() {
                        source_id.remove();
                    }

                    if x <= 16.0 && y <= 16.0 {
                        show_overlay_drawer_from_hover(&app_for_motion, Some(event.time()));
                    } else if y <= 4.0 {
                        show_overlay_url_bar_from_hover(&app_for_motion);
                    }
                }
                glib::Propagation::Proceed
            });

            let timer_for_leave = left_edge_timer_id.clone();
            wv.connect_leave_notify_event(move |_wv, _event| {
                if let Some(source_id) = timer_for_leave.borrow_mut().take() {
                    source_id.remove();
                }
                glib::Propagation::Proceed
            });

            let app_for_click = app_handle.clone();
            let timer_for_click = left_edge_timer_id.clone();
            wv.connect_button_press_event(move |_wv, event| {
                let (x, _y) = event.position();
                if x <= 12.0 {
                    if let Some(source_id) = timer_for_click.borrow_mut().take() {
                        source_id.remove();
                    }
                    show_overlay_drawer_from_hover(&app_for_click, Some(event.time()));
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            });

            // Context menu handling
            // Note: Avoid custom GAction without window ActionGroup registration which triggers
            // GLib-GObject-CRITICAL g_signal_handlers_disconnect_matched and teardown crashes in WebKit2GTK.

            // Never block popups / window.open() by default
            use webkit2gtk::{DownloadExt, SettingsExt};
            if let Some(settings) = WebViewExt::settings(&wv) {
                settings.set_javascript_can_open_windows_automatically(true);
                if crate::settings::get_settings().map(|s| s.disable_cors).unwrap_or(false) {
                    settings.set_disable_web_security(true);
                }
            }

            // Handle all WebKitGTK downloads (including <a download>, Content-Disposition, and Save Image As)
            let app_for_dl = app_handle.clone();
            if let Some(ctx) = WebViewExt::context(&wv) {
                let already_hooked = unsafe { ctx.data::<bool>("yab-dl-hooked").is_some() };
                if !already_hooked {
                    unsafe { ctx.set_data("yab-dl-hooked", true); }
                    ctx.connect_download_started(move |_ctx, download| {
                        use gtk::prelude::*;
                        use webkit2gtk::URIRequestExt;

                        #[derive(serde::Serialize, Clone)]
                        #[serde(rename_all = "camelCase")]
                        struct DownloadStartedPayload {
                            id: String,
                            filename: String,
                            path: String,
                        }

                        #[derive(serde::Serialize, Clone)]
                        #[serde(rename_all = "camelCase")]
                        struct DownloadFinishedPayload {
                            id: String,
                            path: String,
                        }

                        #[derive(serde::Serialize, Clone)]
                        #[serde(rename_all = "camelCase")]
                        struct DownloadFailedPayload {
                            id: String,
                            error: String,
                        }

                        let download_url = download
                            .request()
                            .and_then(|r| r.uri())
                            .map(|u| u.to_string())
                            .unwrap_or_default();

                        let suggested = download_url
                            .split('?')
                            .next()
                            .and_then(|p| p.rsplit('/').next())
                            .filter(|s| !s.is_empty())
                            .unwrap_or("download")
                            .to_string();

                        let dialog = gtk::FileChooserDialog::with_buttons(
                            Some("Save File"),
                            gtk::Window::NONE,
                            gtk::FileChooserAction::Save,
                            &[
                                ("Cancel", gtk::ResponseType::Cancel),
                                ("Save", gtk::ResponseType::Accept),
                            ],
                        );
                        dialog.set_current_name(&suggested);
                        dialog.set_do_overwrite_confirmation(true);
                        let resp = dialog.run();
                        let chosen = if resp == gtk::ResponseType::Accept {
                            dialog.filename()
                        } else {
                            None
                        };
                        unsafe {
                            dialog.destroy();
                        }

                        // Always silence WebKitGTK's own download; we handle the actual download in Rust
                        download.set_destination("file:///dev/null");

                        if let Some(path) = chosen {
                            if !download_url.is_empty() {
                                let path_str = path.to_string_lossy().to_string();
                                let filename = path
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or(&suggested)
                                    .to_string();
                                let dl_id = format!(
                                    "dl-{}",
                                    std::time::SystemTime::now()
                                        .duration_since(std::time::UNIX_EPOCH)
                                        .map(|d| d.as_millis())
                                        .unwrap_or(0)
                                );

                                if let Some(overlay) = app_for_dl.get_webview_window("overlay") {
                                    let _ = overlay.emit(
                                        "download-started",
                                        DownloadStartedPayload {
                                            id: dl_id.clone(),
                                            filename,
                                            path: path_str.clone(),
                                        },
                                    );
                                }

                                let app_dl = app_for_dl.clone();
                                tauri::async_runtime::spawn(async move {
                                    let result: Result<(), String> = async {
                                        let resp = reqwest::Client::new()
                                            .get(&download_url)
                                            .send()
                                            .await
                                            .map_err(|e| e.to_string())?;
                                        if !resp.status().is_success() {
                                            return Err(format!("HTTP {}", resp.status()));
                                        }
                                        let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
                                        std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
                                        Ok(())
                                    }
                                    .await;

                                    if let Some(overlay) = app_dl.get_webview_window("overlay") {
                                        match result {
                                            Ok(()) => {
                                                let _ = overlay.emit(
                                                    "download-finished",
                                                    DownloadFinishedPayload {
                                                        id: dl_id,
                                                        path: path_str,
                                                    },
                                                );
                                            }
                                            Err(err) => {
                                                let _ = overlay.emit(
                                                    "download-failed",
                                                    DownloadFailedPayload {
                                                        id: dl_id,
                                                        error: err,
                                                    },
                                                );
                                            }
                                        }
                                    }
                                });
                            }
                        }
                    });
                }
            }

            // Intercept target="_blank" / new window actions via decide_policy
            let app_for_policy = app_handle.clone();
            wv.connect_decide_policy(move |_wv, decision, decision_type| {
                if decision_type == webkit2gtk::PolicyDecisionType::NewWindowAction {
                    use webkit2gtk::{NavigationPolicyDecisionExt, PolicyDecisionExt, URIRequestExt};
                    if let Some(nav_decision) = decision.downcast_ref::<webkit2gtk::NavigationPolicyDecision>() {
                        if let Some(nav_action) = nav_decision.navigation_action() {
                            if let Some(uri) = nav_action.request().and_then(|req| req.uri()) {
                                let url_str = uri.to_string();
                                if !url_str.is_empty() {
                                    let path_part = url_str.split('?').next().unwrap_or(&url_str).to_lowercase();
                                    let is_image_url = [".jpg", ".jpeg", ".png", ".webp", ".gif", ".bmp", ".svg", ".avif"]
                                        .iter()
                                        .any(|ext| path_part.ends_with(ext));
                                    if is_image_url {
                                        use gtk::prelude::*;
                                        let suggested = url_str
                                            .split('?')
                                            .next()
                                            .and_then(|p| p.rsplit('/').next())
                                            .filter(|s| !s.is_empty())
                                            .unwrap_or("image.jpg")
                                            .to_string();
                                        let dialog = gtk::FileChooserDialog::with_buttons(
                                            Some("Save File"),
                                            gtk::Window::NONE,
                                            gtk::FileChooserAction::Save,
                                            &[
                                                ("Cancel", gtk::ResponseType::Cancel),
                                                ("Save", gtk::ResponseType::Accept),
                                            ],
                                        );
                                        dialog.set_current_name(&suggested);
                                        dialog.set_do_overwrite_confirmation(true);
                                        let resp = dialog.run();
                                        let chosen = if resp == gtk::ResponseType::Accept {
                                            dialog.filename()
                                        } else {
                                            None
                                        };
                                        unsafe {
                                            dialog.destroy();
                                        }
                                        if let Some(path) = chosen {
                                            let url_clone = url_str.clone();
                                            tauri::async_runtime::spawn(async move {
                                                if let Ok(resp) = reqwest::Client::new().get(&url_clone).send().await {
                                                    if resp.status().is_success() {
                                                        if let Ok(bytes) = resp.bytes().await {
                                                            let _ = std::fs::write(&path, &bytes);
                                                        }
                                                    }
                                                }
                                            });
                                        }
                                        decision.ignore();
                                        return true;
                                    }
                                    if let Some(overlay) = app_for_policy.get_webview_window("overlay") {
                                        let is_ctrl_or_middle = (nav_action.modifiers() & gdk::ModifierType::CONTROL_MASK.bits()) != 0 || nav_action.mouse_button() == 2;
                                        let _ = overlay.emit(
                                            "open-url-in-new-tab",
                                            serde_json::json!({
                                                "url": url_str,
                                                "background": is_ctrl_or_middle,
                                            }),
                                        );
                                    }
                                    decision.ignore();
                                    return true;
                                }
                            }
                        }
                    }
                }
                false
            });
        });
    }

    if is_background {
        if let Some(new_wv) = app.get_webview(&tab_id) {
            let _ = new_wv.hide();
        }
    }

    // Overlay hiding is finalized by Angular's closeDrawerAndHide() after painting one transparent frame
    Ok(tab_id)
}

#[tauri::command]
pub fn close_tab(app: AppHandle, tab_id: String) -> Result<(), String> {
    if let Ok(mut guard) = ACTIVE_TAB_ID.lock() {
        if guard.as_deref() == Some(tab_id.as_str()) {
            *guard = None;
        }
    }
    if let Ok(mut profiles) = tab_profiles().lock() {
        profiles.remove(&tab_id);
    }
    if let Some(wv) = app.get_webview(&tab_id) {
        wv.close().map_err(|e| e.to_string())?;
    }
    let has_other_tabs = app
        .webviews()
        .keys()
        .any(|k| k.starts_with("tab-") && k != &tab_id);
    if !has_other_tabs {
        update_main_window_title(&app, None);
        #[cfg(target_os = "linux")]
        update_main_window_icon(&app, None);
    }
    Ok(())
}

#[tauri::command]
pub async fn freeze_tab(app: AppHandle, tab_id: String) -> Result<(f64, f64), String> {
    let mut scroll = (0.0_f64, 0.0_f64);
    if let Some(wv) = app.get_webview(&tab_id) {
        #[cfg(target_os = "linux")]
        {
            let (tx, rx) = tokio::sync::oneshot::channel::<(f64, f64)>();
            let tx_cell = std::sync::Mutex::new(Some(tx));
            let _ = wv.with_webview(move |platform_webview| {
                let inner = platform_webview.inner();
                let script = "JSON.stringify([window.scrollX || 0, window.scrollY || 0])";
                inner.evaluate_javascript(
                    script,
                    None,
                    None,
                    None::<&webkit2gtk::gio::Cancellable>,
                    move |res| {
                        let mut parsed = (0.0_f64, 0.0_f64);
                        if let Ok(val) = res {
                            let s = val.to_string();
                            if let Ok(arr) = serde_json::from_str::<Vec<f64>>(s.as_str()) {
                                if arr.len() >= 2 {
                                    parsed = (arr[0], arr[1]);
                                }
                            }
                        }
                        if let Ok(mut guard) = tx_cell.lock() {
                            if let Some(sender) = guard.take() {
                                let _ = sender.send(parsed);
                            }
                        }
                    },
                );
            });
            if let Ok(Ok(pos)) = tokio::time::timeout(std::time::Duration::from_millis(500), rx).await {
                scroll = pos;
            }
        }
        if let Ok(mut guard) = ACTIVE_TAB_ID.lock() {
            if guard.as_deref() == Some(tab_id.as_str()) {
                *guard = None;
            }
        }
        wv.close().map_err(|e| e.to_string())?;
    }
    Ok(scroll)
}

#[tauri::command]
pub fn restore_tab_scroll(app: AppHandle, tab_id: String, scroll_x: f64, scroll_y: f64) -> Result<(), String> {
    if let Some(wv) = app.get_webview(&tab_id) {
        let js = format!("window.scrollTo({}, {});", scroll_x, scroll_y);
        wv.eval(&js).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn switch_tab(app: AppHandle, tab_id: String) -> Result<(), String> {
    set_active_tab_id(Some(tab_id.clone()));
    for (label, wv) in app.webviews() {
        if label.starts_with("tab-") {
            if label == tab_id {
                let _ = wv.show();
                let _ = wv.set_focus();
                #[cfg(target_os = "linux")]
                {
                    let app_clone = app.clone();
                    let id_clone = tab_id.clone();
                    let _ = wv.with_webview(move |platform_webview| {
                        let inner = platform_webview.inner();
                        let title = inner.title().map(|t| t.to_string());
                        update_main_window_title(&app_clone, title.as_deref());
                        update_main_window_icon(&app_clone, None);
                        sync_webview_favicon(&app_clone, &id_clone, &inner);
                        emit_nav_state(&app_clone, &id_clone, &inner);
                        let zoom_percent = (inner.zoom_level() * 100.0).round() as i32;
                        if let Some(overlay) = app_clone.get_webview_window("overlay") {
                            let _ = overlay.emit(
                                "tab-zoom-changed",
                                TabZoomPayload {
                                    tab_id: id_clone,
                                    zoom_percent,
                                },
                            );
                        }
                    });
                }
            } else {
                let _ = wv.hide();
            }
        }
    }
    Ok(())
}

pub fn open_or_focus_tab(
    app: &AppHandle,
    url: &str,
    profile: Option<&str>,
) -> Result<String, String> {
    let target_url = if !url.starts_with("http://")
        && !url.starts_with("https://")
        && !url.starts_with("file://")
    {
        Url::parse(&format!("https://{}", url)).map_err(|e| e.to_string())?
    } else {
        Url::parse(url).map_err(|e| e.to_string())?
    };

    let target_profile = normalize_profile(profile);

    let existing_tab_id = {
        let profiles = tab_profiles().lock().ok();
        app.webviews().into_iter().find_map(|(label, wv)| {
            if !label.starts_with("tab-") {
                return None;
            }
            let tab_profile = profiles
                .as_ref()
                .and_then(|map| map.get(&label).cloned())
                .unwrap_or_else(|| "default".to_string());
            if tab_profile != target_profile {
                return None;
            }
            let current_url = wv.url().ok()?;
            if current_url == target_url {
                Some(label)
            } else {
                None
            }
        })
    };

    if let Some(tab_id) = existing_tab_id {
        switch_tab(app.clone(), tab_id.clone())?;
        if let Some(overlay) = app.get_webview_window("overlay") {
            let _ = overlay.emit(
                "switch-tab-request",
                serde_json::json!({ "tabId": tab_id }),
            );
        }
        return Ok(tab_id);
    }

    if let Some(overlay) = app.get_webview_window("overlay") {
        let _ = overlay.emit(
            "open-url-in-new-tab",
            serde_json::json!({
                "url": target_url.to_string(),
                "profile": profile,
            }),
        );
        return Ok(String::new());
    }

    open_tab(
        app.clone(),
        target_url.to_string(),
        None,
        profile.map(|s| s.to_string()),
        Some(false),
    )
}

#[tauri::command]
pub fn navigate_tab(app: AppHandle, tab_id: String, url: String) -> Result<(), String> {
    let parsed_url = if !url.starts_with("http://") && !url.starts_with("https://") {
        Url::parse(&format!("https://{}", url)).map_err(|e| e.to_string())?
    } else {
        Url::parse(&url).map_err(|e| e.to_string())?
    };

    if let Some(wv) = app.get_webview(&tab_id) {
        crate::history::record_visit(parsed_url.as_str(), true);
        set_active_tab_id(Some(tab_id));
        wv.navigate(parsed_url)
            .map_err(|e| e.to_string())?;
    } else {
        // New empty tab has no webview yet: create a dedicated child webview for this tab_id
        open_tab(app.clone(), url, Some(tab_id), None, None)?;
    }
    Ok(())
}

#[tauri::command]
pub fn go_back(app: AppHandle, tab_id: Option<String>) -> Result<(), String> {
    go_back_active_tab(&app, tab_id.as_deref());
    Ok(())
}

#[tauri::command]
pub fn go_forward(app: AppHandle, tab_id: Option<String>) -> Result<(), String> {
    go_forward_active_tab(&app, tab_id.as_deref());
    Ok(())
}

#[tauri::command]
pub fn find_in_page(app: AppHandle, tab_id: Option<String>, query: String) -> Result<(), String> {
    if let Some(wv) = get_active_tab_webview(&app, tab_id.as_deref()) {
        #[cfg(target_os = "linux")]
        {
            use webkit2gtk::{FindControllerExt, FindOptions, WebViewExt};
            let q = query;
            let _ = wv.with_webview(move |platform_webview| {
                let inner = platform_webview.inner();
                if let Some(fc) = inner.find_controller() {
                    if q.is_empty() {
                        fc.search_finish();
                    } else {
                        let opts = (FindOptions::CASE_INSENSITIVE | FindOptions::WRAP_AROUND).bits();
                        fc.search(&q, opts, 1000);
                        fc.count_matches(&q, opts, 1000);
                    }
                }
            });
        }
    }
    Ok(())
}

#[tauri::command]
pub fn find_next(app: AppHandle, tab_id: Option<String>) -> Result<(), String> {
    if let Some(wv) = get_active_tab_webview(&app, tab_id.as_deref()) {
        #[cfg(target_os = "linux")]
        {
            use webkit2gtk::{FindControllerExt, WebViewExt};
            let _ = wv.with_webview(|platform_webview| {
                if let Some(fc) = platform_webview.inner().find_controller() {
                    fc.search_next();
                }
            });
        }
    }
    Ok(())
}

#[tauri::command]
pub fn find_previous(app: AppHandle, tab_id: Option<String>) -> Result<(), String> {
    if let Some(wv) = get_active_tab_webview(&app, tab_id.as_deref()) {
        #[cfg(target_os = "linux")]
        {
            use webkit2gtk::{FindControllerExt, WebViewExt};
            let _ = wv.with_webview(|platform_webview| {
                if let Some(fc) = platform_webview.inner().find_controller() {
                    fc.search_previous();
                }
            });
        }
    }
    Ok(())
}

#[tauri::command]
pub fn clear_find_in_page(app: AppHandle, tab_id: Option<String>) -> Result<(), String> {
    if let Some(wv) = get_active_tab_webview(&app, tab_id.as_deref()) {
        #[cfg(target_os = "linux")]
        {
            use webkit2gtk::{FindControllerExt, WebViewExt};
            let _ = wv.with_webview(|platform_webview| {
                if let Some(fc) = platform_webview.inner().find_controller() {
                    fc.search_finish();
                }
            });
        }
    }
    Ok(())
}

#[tauri::command]
pub fn print_tab(app: AppHandle, tab_id: Option<String>) -> Result<(), String> {
    print_active_tab(&app, tab_id.as_deref());
    Ok(())
}

#[tauri::command]
pub fn toggle_fullscreen_window(app: AppHandle) -> Result<(), String> {
    toggle_fullscreen_internal(&app);
    Ok(())
}

#[tauri::command]
pub fn exit_fullscreen_window(app: AppHandle) -> Result<(), String> {
    if IS_FULLSCREEN.load(Ordering::SeqCst) {
        toggle_fullscreen_internal(&app);
    }
    Ok(())
}

#[tauri::command]
pub fn reload_tab(app: AppHandle, tab_id: Option<String>, bypass_cache: bool) -> Result<(), String> {
    reload_active_tab_internal(&app, tab_id.as_deref(), bypass_cache);
    Ok(())
}

#[tauri::command]
pub fn zoom_tab(app: AppHandle, tab_id: Option<String>, action: String) -> Result<(), String> {
    zoom_active_tab(&app, tab_id.as_deref(), &action);
    Ok(())
}

#[tauri::command]
pub fn clear_browsing_data(app: AppHandle) -> Result<(), String> {
    crate::history::clear_history();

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
        let base_path = std::path::PathBuf::from(home).join(".local/share/yab");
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
pub fn show_overlay_permission(app: AppHandle) -> Result<(), String> {
    show_overlay_url_bar_with_height(&app, 240.0, true);
    Ok(())
}

#[tauri::command]
pub fn show_overlay(app: AppHandle, mode: String) -> Result<(), String> {
    match mode.as_str() {
        "drawer" | "full" => show_overlay_full(&app),
        "permission" => {
            show_overlay_url_bar_with_height(&app, 240.0, true);
        }
        "url_bar_focus" => show_overlay_url_bar_only(&app, true),
        _ => show_overlay_url_bar_only(&app, false),
    }
    Ok(())
}

#[tauri::command]
pub fn set_overlay_height(app: AppHandle, height: f64) -> Result<(), String> {
    let target_h = (height.round() as usize).max(DEFAULT_URL_BAR_OVERLAY_HEIGHT);
    OVERLAY_URL_BAR_HEIGHT.store(target_h, Ordering::SeqCst);
    if OVERLAY_MODE.load(Ordering::SeqCst) == OVERLAY_MODE_URL_BAR {
        sync_overlay_geometry(&app);
    }
    Ok(())
}

#[tauri::command]
pub fn hide_overlay(app: AppHandle) -> Result<(), String> {
    hide_overlay_window(&app);
    Ok(())
}

fn build_autofill_script(
    username: &str,
    password: &str,
    only_if_empty: bool,
    focus_password: bool,
) -> Result<String, String> {
    let user_json = serde_json::to_string(username).map_err(|e| e.to_string())?;
    let pass_json = serde_json::to_string(password).map_err(|e| e.to_string())?;

    Ok(format!(
        r#"
        (function() {{
            var u = {user_json};
            var p = {pass_json};
            var onlyIfEmpty = {only_if_empty};
            var focusPw = {focus_password};

            function isVisible(el) {{
                if (!el || el.disabled || el.type === 'hidden') return false;
                var style = window.getComputedStyle(el);
                if (!style || style.display === 'none' || style.visibility === 'hidden' || style.opacity === '0') return false;
                var rects = el.getClientRects();
                return !!(rects && rects.length > 0);
            }}

            function setNativeValue(el, val) {{
                if (!el) return;
                var proto = Object.getPrototypeOf(el);
                var desc = Object.getOwnPropertyDescriptor(proto, 'value')
                    || Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value');
                if (desc && desc.set) {{
                    desc.set.call(el, val);
                }} else {{
                    el.value = val;
                }}
                el.dispatchEvent(new Event('input', {{ bubbles: true }}));
                el.dispatchEvent(new Event('change', {{ bubbles: true }}));
            }}

            function findUsername(pwEl) {{
                function searchScope(scope) {{
                    var inputs = Array.prototype.slice.call(scope.querySelectorAll('input'));
                    var pwIdx = inputs.indexOf(pwEl);
                    var candidates = [];
                    for (var i = 0; i < inputs.length; i++) {{
                        var inp = inputs[i];
                        if (inp === pwEl) continue;
                        var t = (inp.type || 'text').toLowerCase();
                        if (t !== 'email' && t !== 'text' && t !== 'tel' && t !== 'username') continue;
                        if (!isVisible(inp)) continue;
                        var hint = ((inp.autocomplete || '') + ' ' + (inp.name || '') + ' ' + (inp.id || '') + ' ' + t).toLowerCase();
                        var score = 0;
                        if (t === 'email' || hint.indexOf('email') !== -1) score += 30;
                        if (hint.indexOf('user') !== -1 || hint.indexOf('login') !== -1 || hint.indexOf('account') !== -1) score += 25;
                        if (pwIdx !== -1 && i < pwIdx) score += 20 - Math.min(19, pwIdx - i);
                        candidates.push({{ el: inp, score: score }});
                    }}
                    candidates.sort(function(a, b) {{ return b.score - a.score; }});
                    return candidates.length > 0 ? candidates[0].el : null;
                }}
                if (pwEl && pwEl.form) {{
                    var inForm = searchScope(pwEl.form);
                    if (inForm) return inForm;
                }}
                return searchScope(document);
            }}

            var pwInputs = Array.prototype.slice.call(document.querySelectorAll('input[type="password"]')).filter(isVisible);
            var pwEl = pwInputs[0] || null;
            if (!pwEl) return;

            var userEl = findUsername(pwEl);
            if (onlyIfEmpty) {{
                var existingPw = (pwEl.value || '').trim();
                var existingUser = userEl ? (userEl.value || '').trim() : '';
                if (existingPw.length > 0) return;
                if (existingUser.length > 0 && existingUser !== u) return;
            }}

            if (userEl) {{
                setNativeValue(userEl, u);
            }}
            setNativeValue(pwEl, p);
            if (focusPw) {{
                pwEl.focus();
            }}
        }})();
        "#,
        user_json = user_json,
        pass_json = pass_json,
        only_if_empty = only_if_empty,
        focus_password = focus_password
    ))
}

/// Fills a saved credential into the active tab's login form after verifying Exact Origin Match in Rust.
#[tauri::command]
pub fn autofill_credential(app: AppHandle, tab_id: String, username: String) -> Result<(), String> {
    use crate::credentials::{CredentialsStore, HybridCredentialsStore};

    let wv = app
        .get_webview(&tab_id)
        .ok_or("Target tab webview not found")?;
    let current_url = wv.url().map_err(|e| e.to_string())?;
    let origin = crate::credentials::extract_origin(current_url.as_str())
        .ok_or("Current page does not have a valid HTTP(S) origin")?;

    let store = HybridCredentialsStore::new();
    let saved_list = store.get_all_for_origin(&origin)?;
    let cred = saved_list
        .into_iter()
        .find(|c| c.username == username)
        .ok_or("No matching saved credential for this origin")?;

    let fill_script = build_autofill_script(&cred.username, &cred.password, false, true)?;
    wv.eval(&fill_script).map_err(|e| e.to_string())?;
    hide_overlay_window(&app);
    Ok(())
}

#[tauri::command]
pub fn open_downloaded_file(path: String) -> Result<(), String> {
    std::process::Command::new("xdg-open")
        .arg(&path)
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn show_in_folder(path: String) -> Result<(), String> {
    let file_uri = format!("file://{}", path);
    let dbus_ok = std::process::Command::new("dbus-send")
        .args([
            "--session",
            "--dest=org.freedesktop.FileManager1",
            "--type=method_call",
            "/org/freedesktop/FileManager1",
            "org.freedesktop.FileManager1.ShowItems",
            &format!("array:string:{}", file_uri),
            "string:",
        ])
        .spawn()
        .is_ok();
    if !dbus_ok {
        let target = std::path::Path::new(&path)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or(path);
        std::process::Command::new("xdg-open")
            .arg(&target)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
thread_local! {
    static PENDING_PERMISSIONS: std::cell::RefCell<std::collections::HashMap<String, (webkit2gtk::PermissionRequest, String, String)>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

#[tauri::command]
pub fn respond_permission_request(
    app: tauri::AppHandle,
    request_id: String,
    allow: bool,
    remember: bool,
) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let _ = app.run_on_main_thread(move || {
            use webkit2gtk::PermissionRequestExt;
            let entry = PENDING_PERMISSIONS.with(|cell| cell.borrow_mut().remove(&request_id));
            if let Some((req, origin, perm_type)) = entry {
                if allow {
                    req.allow();
                } else {
                    req.deny();
                }
                if remember {
                    let decision = if allow { "allow" } else { "deny" };
                    let ts = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0);
                    let _ = crate::db::with_db(|conn| {
                        conn.execute(
                            "INSERT INTO site_permissions (origin, permission_type, decision, updated_at)
                             VALUES (?1, ?2, ?3, ?4)
                             ON CONFLICT(origin, permission_type) DO UPDATE SET
                               decision = excluded.decision,
                               updated_at = excluded.updated_at",
                            rusqlite::params![origin, perm_type, decision, ts],
                        )
                        .map_err(|e| e.to_string())?;
                        Ok(())
                    });
                }
            }
        });
    }
    Ok(())
}

#[tauri::command]
pub fn set_tab_muted(app: tauri::AppHandle, tab_id: String, muted: bool) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        if let Some(wv) = app.get_webview(&tab_id) {
            let _ = wv.with_webview(move |platform_wv| {
                use webkit2gtk::WebViewExt;
                platform_wv.inner().set_is_muted(muted);
            });
        }
    }
    Ok(())
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SitePermissionEntry {
    pub id: i64,
    pub origin: String,
    pub permission_type: String,
    pub decision: String,
}

#[tauri::command]
pub fn get_site_permissions() -> Result<Vec<SitePermissionEntry>, String> {
    crate::db::with_db(|conn| {
        let mut stmt = conn
            .prepare("SELECT id, origin, permission_type, decision FROM site_permissions ORDER BY updated_at DESC")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                Ok(SitePermissionEntry {
                    id: row.get(0)?,
                    origin: row.get(1)?,
                    permission_type: row.get(2)?,
                    decision: row.get(3)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut list = Vec::new();
        for row in rows {
            list.push(row.map_err(|e| e.to_string())?);
        }
        Ok(list)
    })
}

#[tauri::command]
pub fn delete_site_permission(id: i64) -> Result<(), String> {
    crate::db::with_db(|conn| {
        conn.execute("DELETE FROM site_permissions WHERE id = ?1", rusqlite::params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    })
}