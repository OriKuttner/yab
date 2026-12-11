use std::fs;
use std::path::PathBuf;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};
use url::Url;

/// Opens a standalone PWA window without browser chrome / overlay.
pub fn open_pwa_window(
    app: &AppHandle,
    target_url: &str,
    title: Option<&str>,
    _profile: Option<&str>,
) -> Result<(), String> {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    target_url.hash(&mut hasher);
    let window_label = format!("pwa-{:x}", hasher.finish());

    // If a PWA window for this URL is already open, bring it to focus instead of opening a duplicate
    if let Some(existing_win) = app.get_webview_window(&window_label) {
        let _ = existing_win.unminimize();
        let _ = existing_win.show();
        let _ = existing_win.set_focus();
        return Ok(());
    }

    let parsed_url = Url::parse(target_url).map_err(|e| format!("Invalid PWA URL: {}", e))?;
    let initial_title = title.unwrap_or("");

    let ua = crate::tabs::get_user_agent();
    let mut builder = WebviewWindowBuilder::new(app, &window_label, WebviewUrl::External(parsed_url))
        .title(initial_title)
        .inner_size(1024.0, 768.0)
        .resizable(true)
        .decorations(true)
        .user_agent(&ua);

    if let Some(prof) = _profile {
        let p_path = if prof.starts_with('/') {
            std::path::PathBuf::from(prof)
        } else {
            let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
            std::path::PathBuf::from(home).join(".config").join("yab").join("profiles").join(prof)
        };
        builder = builder.data_directory(p_path);
    }

    let window = builder
        .build()
        .map_err(|e| format!("Failed to create PWA window: {}", e))?;

    #[cfg(target_os = "linux")]
    {
        use gtk::prelude::*;
        if let Ok(gtk_win) = window.gtk_window() {
            let win_for_keys = window.clone();
            gtk_win.connect_key_press_event(move |_w, event| {
                handle_pwa_key_press(&win_for_keys, event)
            });
        }

        use webkit2gtk::{SettingsExt, WebViewExt};
        let win = window.clone();
        let has_explicit_title = title.is_some();
        let _ = window.with_webview(move |platform_webview| {
            let wv = platform_webview.inner();

            // Enable developer tools (Inspect Element, F12, Ctrl+Shift+I)
            if let Some(settings) = WebViewExt::settings(&wv) {
                settings.set_enable_developer_extras(true);
            }

            if let Some(ucm) = WebViewExt::user_content_manager(&wv) {
                setup_clipboard_bridge(&ucm, Some(&wv));
            }

            setup_pwa_downloads(&wv);
            setup_pwa_script_dialogs(&wv);

            // Route key press events directly from the webview to handle_pwa_key_press
            let win_for_pwa_keys = win.clone();
            wv.connect_key_press_event(move |_wv, event| {
                handle_pwa_key_press(&win_for_pwa_keys, event)
            });

            if !has_explicit_title {
                let win_clone = win.clone();
                wv.connect_title_notify(move |v| {
                    if let Some(t) = v.title() {
                        if !t.is_empty() {
                            let _ = win_clone.set_title(&t);
                        }
                    }
                });
            }
        });
    }

    Ok(())
}

#[cfg(target_os = "linux")]
fn handle_pwa_key_press(win: &tauri::WebviewWindow, event: &gdk::EventKey) -> glib::Propagation {
    use gdk::keys::constants as keys;
    use gdk::keys::Key;
    use webkit2gtk::{WebInspectorExt, WebViewExt};

    let state = event.state();
    let hw = event.hardware_keycode();
    let is_ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
    let is_shift = state.contains(gdk::ModifierType::SHIFT_MASK);
    let is_alt = state.contains(gdk::ModifierType::MOD1_MASK);
    let keyval = event.keyval();

    // Resolve the physical key's base Latin keyval (group 0, level 0) for layout independence
    let base_keyval = gdk::Display::default()
        .and_then(|d| gdk::Keymap::for_display(&d))
        .and_then(|km| km.translate_keyboard_state(hw as u32, gdk::ModifierType::empty(), 0))
        .map(|(k, _, _, _)| Key::from(k));

    let matches = |vals: &[Key], hw_codes: &[u16]| -> bool {
        vals.contains(&keyval)
            || base_keyval.map_or(false, |bk| vals.contains(&bk))
            || hw_codes.contains(&hw)
    };

    // F5 / Ctrl+R - Reload
    if (!is_ctrl && !is_alt && keyval == keys::F5)
        || (is_ctrl && !is_shift && !is_alt && matches(&[keys::r, keys::R], &[27]))
    {
        let _ = win.with_webview(|platform_webview| {
            platform_webview.inner().reload();
        });
        return glib::Propagation::Stop;
    }

    // Ctrl+Shift+R / Ctrl+F5 - Hard reload
    if (is_ctrl && is_shift && matches(&[keys::r, keys::R], &[27]))
        || (is_ctrl && keyval == keys::F5)
    {
        let _ = win.with_webview(|platform_webview| {
            platform_webview.inner().reload_bypass_cache();
        });
        return glib::Propagation::Stop;
    }

    // Ctrl + '+' / '=' / KP_Add - Zoom In
    if is_ctrl && !is_alt && matches(&[keys::plus, keys::equal, keys::KP_Add], &[21, 86]) {
        let _ = win.with_webview(|platform_webview| {
            let wv = platform_webview.inner();
            let current = wv.zoom_level();
            wv.set_zoom_level((current + 0.1).min(5.0));
        });
        return glib::Propagation::Stop;
    }

    // Ctrl + '-' / '_' / KP_Subtract - Zoom Out
    if is_ctrl && !is_alt && matches(&[keys::minus, keys::underscore, keys::KP_Subtract], &[20, 82]) {
        let _ = win.with_webview(|platform_webview| {
            let wv = platform_webview.inner();
            let current = wv.zoom_level();
            wv.set_zoom_level((current - 0.1).max(0.2));
        });
        return glib::Propagation::Stop;
    }

    // Ctrl + '0' - Reset zoom
    if is_ctrl && !is_shift && !is_alt && matches(&[keys::_0, keys::KP_0], &[19, 90]) {
        let _ = win.with_webview(|platform_webview| {
            platform_webview.inner().set_zoom_level(1.0);
        });
        return glib::Propagation::Stop;
    }

    // F12 / Ctrl+Shift+I - DevTools
    if (!is_ctrl && !is_alt && keyval == keys::F12)
        || (is_ctrl && is_shift && matches(&[keys::i, keys::I], &[31]))
    {
        let _ = win.with_webview(|platform_webview| {
            if let Some(inspector) = platform_webview.inner().inspector() {
                inspector.show();
            }
        });
        return glib::Propagation::Stop;
    }

    // Ctrl + S - Capture screenshot to clipboard and show toast
    if is_ctrl && !is_alt && matches(&[keys::s, keys::S], &[39]) {
        let _ = win.with_webview(|platform_webview| {
            use gtk::prelude::*;
            use webkit2gtk::WebViewExt;
            let wv = platform_webview.inner();
            let width = wv.allocated_width();
            let height = wv.allocated_height();
            if width > 0 && height > 0 {
                let surface = gdk::cairo::ImageSurface::create(gdk::cairo::Format::ARgb32, width, height);
                if let Ok(surface) = surface {
                    if let Ok(cr) = gdk::cairo::Context::new(&surface) {
                        wv.draw(&cr);
                        if let Some(pixbuf) = gdk::pixbuf_get_from_surface(&surface, 0, 0, width, height) {
                            let clipboard = gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD);
                            clipboard.set_image(&pixbuf);
                            wv.evaluate_javascript(
                                "(()=>{let t=document.createElement('div');t.textContent='Screen shot copied to clipboard';t.style.cssText='position:fixed;bottom:24px;left:50%;transform:translateX(-50%);background:#1f2937;color:#fff;padding:10px 20px;border-radius:8px;font-family:sans-serif;font-size:14px;box-shadow:0 4px 12px rgba(0,0,0,0.3);z-index:2147483647;pointer-events:none;transition:opacity 0.3s;';document.body.appendChild(t);setTimeout(()=>{t.style.opacity='0';setTimeout(()=>t.remove(),300);},2500);})();",
                                None,
                                None,
                                None::<&webkit2gtk::gio::Cancellable>,
                                |_| (),
                            );
                        }
                    }
                }
            }
        });
        return glib::Propagation::Stop;
    }

    // F11 - Toggle Fullscreen
    if !is_ctrl && !is_alt && keyval == keys::F11 {
        if let Ok(is_fullscreen) = win.is_fullscreen() {
            let _ = win.set_fullscreen(!is_fullscreen);
        }
        return glib::Propagation::Stop;
    }

    // Escape - Exit Fullscreen if active
    if !is_ctrl && !is_shift && !is_alt && keyval == keys::Escape {
        if let Ok(true) = win.is_fullscreen() {
            let _ = win.set_fullscreen(false);
            return glib::Propagation::Stop;
        }
    }

    // Alt + Left - Go Back
    if is_alt && !is_ctrl && keyval == keys::Left {
        let _ = win.with_webview(|platform_webview| {
            platform_webview.inner().go_back();
        });
        return glib::Propagation::Stop;
    }

    // Alt + Right - Go Forward
    if is_alt && !is_ctrl && keyval == keys::Right {
        let _ = win.with_webview(|platform_webview| {
            platform_webview.inner().go_forward();
        });
        return glib::Propagation::Stop;
    }

    glib::Propagation::Proceed
}

/// Linux desktop file installer for PWA.
/// Writes a .desktop file in ~/.local/share/applications/ so it integrates natively with desktop menus.
#[tauri::command]
pub fn install_pwa(
    _app: AppHandle,
    name: String,
    url: String,
    icon_data_url: Option<String>,
) -> Result<String, String> {
    install_pwa_internal(&name, &url, icon_data_url.as_deref())
}

pub fn install_pwa_internal(
    name: &str,
    url: &str,
    icon_data_url: Option<&str>,
) -> Result<String, String> {
    let home = std::env::var("HOME").map_err(|_| "Could not find HOME directory".to_string())?;
    let apps_dir = PathBuf::from(&home).join(".local/share/applications");
    let icons_dir = PathBuf::from(&home).join(".local/share/yab/pwa-icons");

    fs::create_dir_all(&apps_dir).map_err(|e| format!("Failed to create apps dir: {}", e))?;
    fs::create_dir_all(&icons_dir).map_err(|e| format!("Failed to create icons dir: {}", e))?;

    // Create a safe desktop filename from app name
    let safe_id: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    let safe_id = format!("yab-pwa-{}", safe_id.trim_matches('-'));

    // Handle icon saving if provided
    let mut icon_path_str = "web-browser".to_string();
    if let Some(icon_b64) = icon_data_url {
        if let Some(comma_idx) = icon_b64.find(',') {
            let data = &icon_b64[comma_idx + 1..];
            let bytes = glib::base64_decode(data);
            if !bytes.is_empty() {
                let icon_file = icons_dir.join(format!("{}.png", safe_id));
                if fs::write(&icon_file, bytes).is_ok() {
                    icon_path_str = icon_file.to_string_lossy().to_string();
                }
            }
        }
    }

    let desktop_content = format!(
        "[Desktop Entry]\n\
         Version=1.0\n\
         Type=Application\n\
         Name={name}\n\
         Comment=Progressive Web App powered by Vector Browser\n\
         Exec=yab --pwa=\"{url}\"\n\
         Icon={icon}\n\
         Terminal=false\n\
         StartupWMClass=pwa-{safe_id}\n\
         Categories=Network;WebBrowser;\n",
        name = name,
        url = url,
        icon = icon_path_str,
        safe_id = safe_id,
    );

    let desktop_file = apps_dir.join(format!("{}.desktop", safe_id));
    fs::write(&desktop_file, &desktop_content)
        .map_err(|e| format!("Failed to write .desktop file: {}", e))?;

    // Make executable
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = fs::metadata(&desktop_file) {
            let mut perms = metadata.permissions();
            perms.set_mode(0o755);
            let _ = fs::set_permissions(&desktop_file, perms);
        }
    }

    // Also place a desktop shortcut directly on ~/Desktop
    let desktop_dir = PathBuf::from(&home).join("Desktop");
    if desktop_dir.exists() {
        let desktop_shortcut = desktop_dir.join(format!("{}.desktop", safe_id));
        if let Ok(_) = fs::write(&desktop_shortcut, &desktop_content) {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Ok(metadata) = fs::metadata(&desktop_shortcut) {
                    let mut perms = metadata.permissions();
                    perms.set_mode(0o755);
                    let _ = fs::set_permissions(&desktop_shortcut, perms);
                }
            }
            // Mark as trusted in GNOME/MATE if gio is available
            let _ = std::process::Command::new("gio")
                .args(&["set", desktop_shortcut.to_str().unwrap_or(""), "metadata::trusted", "true"])
                .output();
        }
    }

    // Also update desktop database if update-desktop-database exists
    let _ = std::process::Command::new("update-desktop-database")
        .arg(&apps_dir)
        .output();

    Ok(format!("PWA '{}' installed successfully", name))
}

/// JavaScript injected into Webview to detect Web App Manifest and dispatch standard beforeinstallprompt
pub const PWA_INJECTION_SCRIPT: &str = r#"
(function() {
    function logPwa(msg, data) {
        try {
            console.log('[Vector PWA]', msg, data || '');
            if (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.vectorPwa) {
                window.webkit.messageHandlers.vectorPwa.postMessage(JSON.stringify({
                    action: "log",
                    message: msg + (data ? ' ' + JSON.stringify(data) : '')
                }));
            }
        } catch(e) {}
    }

    // logPwa('PWA injection script executing for: ' + window.location.href);

    // Emulate Chrome environment so libraries like Angular CDK Platform don't misidentify as Safari/iOS
    if (!window.chrome) {
        window.chrome = { runtime: {} };
    }
    try {
        Object.defineProperty(navigator, 'vendor', {
            get: () => 'Google Inc.',
            configurable: true
        });
    } catch (e) {}

    // Define standard BeforeInstallPromptEvent polyfill immediately
    if (!window.BeforeInstallPromptEvent) {
        class BeforeInstallPromptEvent extends Event {
            constructor() {
                super('beforeinstallprompt', { bubbles: true, cancelable: true });
                this.platforms = ['web', 'linux'];
                this._userChoiceResolve = null;
                this.userChoice = new Promise(resolve => {
                    this._userChoiceResolve = resolve;
                });
            }

            prompt() {
                logPwa('beforeinstallprompt prompt() was called by application');
                return new Promise((resolve) => {
                    const manifestLink = document.querySelector('link[rel="manifest"]');
                    const manifestUrl = manifestLink ? manifestLink.href : '';
                    
                    const getIconDataUrl = async (iconUrl) => {
                        if (!iconUrl) return null;
                        try {
                            const res = await fetch(iconUrl);
                            const blob = await res.blob();
                            return await new Promise((resFn) => {
                                const reader = new FileReader();
                                reader.onloadend = () => resFn(reader.result);
                                reader.onerror = () => resFn(null);
                                reader.readAsDataURL(blob);
                            });
                        } catch (e) {
                            try {
                                return await new Promise((resFn) => {
                                    const img = new Image();
                                    img.crossOrigin = 'anonymous';
                                    img.onload = () => {
                                        try {
                                            const canvas = document.createElement('canvas');
                                            canvas.width = img.naturalWidth || 192;
                                            canvas.height = img.naturalHeight || 192;
                                            const ctx = canvas.getContext('2d');
                                            ctx.drawImage(img, 0, 0);
                                            resFn(canvas.toDataURL('image/png'));
                                        } catch (err) {
                                            resFn(null);
                                        }
                                    };
                                    img.onerror = () => resFn(null);
                                    img.src = iconUrl;
                                });
                            } catch (err) {
                                return null;
                            }
                        }
                    };

                    const triggerNativeInstall = async (appName, startUrl, iconUrl) => {
                        logPwa('Triggering native install for:', { name: appName, url: startUrl, icon: iconUrl });
                        let iconDataUrl = null;
                        if (iconUrl) {
                            iconDataUrl = await getIconDataUrl(iconUrl);
                            logPwa('Converted icon to data URL, length:', iconDataUrl ? iconDataUrl.length : 0);
                        }
                        if (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.vectorPwa) {
                            window.webkit.messageHandlers.vectorPwa.postMessage(JSON.stringify({
                                action: "install",
                                name: appName,
                                url: startUrl,
                                icon_url: iconDataUrl || iconUrl
                            }));
                        }
                        if (this._userChoiceResolve) {
                            this._userChoiceResolve({ outcome: 'accepted', platform: 'linux' });
                        }
                        resolve({ outcome: 'accepted' });
                    };

                    if (manifestUrl) {
                        fetch(manifestUrl)
                            .then(r => r.json())
                            .then(manifest => {
                                const name = manifest.name || manifest.short_name || document.title || "Web App";
                                let startUrl = manifest.start_url 
                                    ? new URL(manifest.start_url, window.location.href).href 
                                    : window.location.href;
                                let iconUrl = null;
                                if (manifest.icons && manifest.icons.length > 0) {
                                    const sortedIcons = [...manifest.icons].sort((a, b) => {
                                        return (parseInt(b.sizes || "0", 10) || 0) - (parseInt(a.sizes || "0", 10) || 0);
                                    });
                                    iconUrl = new URL(sortedIcons[0].src, manifestUrl).href;
                                } else {
                                    const linkIcon = document.querySelector('link[rel="apple-touch-icon"], link[rel="icon"]');
                                    if (linkIcon && linkIcon.href) {
                                        iconUrl = linkIcon.href;
                                    }
                                }
                                triggerNativeInstall(name, startUrl, iconUrl);
                            })
                            .catch(err => {
                                logPwa('Failed to fetch manifest, falling back to document title:', err);
                                triggerNativeInstall(document.title || "Web App", window.location.href, null);
                            });
                    } else {
                        logPwa('No manifestUrl found, installing with title:', document.title);
                        triggerNativeInstall(document.title || "Web App", window.location.href, null);
                    }
                });
            }
        }

        window.BeforeInstallPromptEvent = BeforeInstallPromptEvent;
    }

    if (!('onbeforeinstallprompt' in window)) {
        window.onbeforeinstallprompt = null;
    }

    let lastEvent = null;
    let promptDispatched = false;
    function dispatchPrompt() {
        if (promptDispatched) return;
        const manifestLink = document.querySelector('link[rel="manifest"]');
        if (!manifestLink) {
            return;
        }

        promptDispatched = true;
        logPwa('dispatchPrompt: Found manifest: ' + manifestLink.href + ', dispatching beforeinstallprompt event');
        const event = new window.BeforeInstallPromptEvent();
        lastEvent = event;
        window.dispatchEvent(event);

        if (typeof window.onbeforeinstallprompt === 'function') {
            logPwa('Calling window.onbeforeinstallprompt handler');
            try { window.onbeforeinstallprompt(event); } catch(e) { logPwa('Error in onbeforeinstallprompt', e); }
        }
        if (window.location.hostname.includes('hbreader.app')) {
            if (localStorage.getItem('pwa-installed') === 'true') {
                logPwa('Found pwa-installed=true in localStorage, clearing it so install button shows');
                localStorage.removeItem('pwa-installed');
            }
        }

        if (window.deferredPrompt === null || window.deferredPrompt === undefined) {
            window.deferredPrompt = event;
            logPwa('Set window.deferredPrompt');
        }
        if (window.pwaServiceInstance && typeof window.pwaServiceInstance.setPrompt === 'function') {
            logPwa('Calling window.pwaServiceInstance.setPrompt');
            try { 
                window.pwaServiceInstance.setPrompt(event); 
                if (typeof window.pwaServiceInstance.updateInstallButtonState === 'function') {
                    window.pwaServiceInstance.updateInstallButtonState();
                }
            } catch(e) { logPwa('Error in pwaServiceInstance.setPrompt', e); }
        }
    }

    if (!window.__vectorPwaListenerWrapped) {
        window.__vectorPwaListenerWrapped = true;
        const originalAddEventListener = window.addEventListener;
        window.addEventListener = function(type, listener, options) {
            originalAddEventListener.call(window, type, listener, options);
            if (type === 'beforeinstallprompt') {
                logPwa('Page registered addEventListener for beforeinstallprompt!');
                if (lastEvent) {
                    logPwa('Immediately replaying existing beforeinstallprompt event to new listener');
                    try {
                        if (typeof listener === 'function') {
                            listener(lastEvent);
                        } else if (listener && typeof listener.handleEvent === 'function') {
                            listener.handleEvent(lastEvent);
                        }
                    } catch (err) {
                        logPwa('Error invoking replayed beforeinstallprompt listener:', err);
                    }
                }
            }
        };
    }

    if (document.readyState === 'loading') {
        document.addEventListener('DOMContentLoaded', dispatchPrompt);
    } else {
        dispatchPrompt();
    }
    window.addEventListener('load', dispatchPrompt);
    setTimeout(dispatchPrompt, 1000);
})();
"#;

fn to_base64(bytes: &[u8]) -> String {
    const CHARSET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut result = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = if chunk.len() > 1 { chunk[1] as usize } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as usize } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        result.push(CHARSET[(n >> 18) & 63] as char);
        result.push(CHARSET[(n >> 12) & 63] as char);
        if chunk.len() > 1 {
            result.push(CHARSET[(n >> 6) & 63] as char);
        } else {
            result.push('=');
        }
        if chunk.len() > 2 {
            result.push(CHARSET[n & 63] as char);
        } else {
            result.push('=');
        }
    }
    result
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct InstalledPwaApp {
    pub id: String,
    pub name: String,
    pub url: String,
    pub icon: String,
    pub desktop_file: String,
}

#[tauri::command]
pub async fn list_installed_pwas() -> Result<Vec<InstalledPwaApp>, String> {
    let mut apps = Vec::new();
    let home = std::env::var("HOME").map_err(|e| e.to_string())?;
    let apps_dir = std::path::Path::new(&home).join(".local/share/applications");
    if !apps_dir.exists() {
        return Ok(apps);
    }

    if let Ok(entries) = std::fs::read_dir(&apps_dir) {
        for entry in entries.flatten() {
            let fname = entry.file_name().to_string_lossy().to_string();
            if fname.starts_with("yab-pwa-") && fname.ends_with(".desktop") {
                let content = std::fs::read_to_string(entry.path()).unwrap_or_default();
                let mut name = String::new();
                let mut url = String::new();
                let mut icon_path = String::new();

                for line in content.lines() {
                    let trimmed = line.trim();
                    if trimmed.starts_with("Name=") && name.is_empty() {
                        name = trimmed[5..].to_string();
                    } else if trimmed.starts_with("Exec=") {
                        if let Some(pos) = trimmed.find("--pwa=") {
                            let raw_url = &trimmed[pos + 6..];
                            url = raw_url.trim_matches('"').trim_matches('\'').to_string();
                        }
                    } else if trimmed.starts_with("Icon=") {
                        icon_path = trimmed[5..].to_string();
                    }
                }

                if !name.is_empty() || !url.is_empty() {
                    let mut icon_data = String::new();
                    if !icon_path.is_empty() {
                        if let Ok(bytes) = std::fs::read(&icon_path) {
                            icon_data = format!("data:image/png;base64,{}", to_base64(&bytes));
                        }
                    }

                    apps.push(InstalledPwaApp {
                        id: fname.clone(),
                        name: if name.is_empty() { fname.clone() } else { name },
                        url,
                        icon: icon_data,
                        desktop_file: fname,
                    });
                }
            }
        }
    }

    Ok(apps)
}

#[tauri::command]
pub async fn uninstall_pwa(desktop_file: String) -> Result<(), String> {
    let home = std::env::var("HOME").map_err(|e| e.to_string())?;
    let apps_dir = std::path::Path::new(&home).join(".local/share/applications");
    let desktop_dir = std::path::Path::new(&home).join("Desktop");
    let icons_dir = std::path::Path::new(&home).join(".local/share/yab/icons");

    let safe_desktop = desktop_file.trim_start_matches('/').to_string();
    let app_desktop = apps_dir.join(&safe_desktop);
    let user_desktop = desktop_dir.join(&safe_desktop);

    let _ = std::fs::remove_file(&app_desktop);
    let _ = std::fs::remove_file(&user_desktop);

    let icon_stem = safe_desktop.trim_end_matches(".desktop");
    let icon_file = icons_dir.join(format!("{}.png", icon_stem));
    let _ = std::fs::remove_file(&icon_file);

    let _ = std::process::Command::new("update-desktop-database")
        .arg(&apps_dir)
        .output();

    Ok(())
}

#[tauri::command]
pub async fn clear_pwa_storage(url: String) -> Result<(), String> {
    let domain = if let Ok(parsed) = url::Url::parse(&url) {
        parsed.host_str().unwrap_or("").to_string()
    } else {
        url.trim_start_matches("https://")
            .trim_start_matches("http://")
            .split('/')
            .next()
            .unwrap_or("")
            .to_string()
    };

    if domain.is_empty() {
        return Err("Invalid URL/Domain".to_string());
    }

    let clean_domain = domain.trim_start_matches("www.").to_lowercase();

    // 1. Clear cookies
    let _ = crate::eval::clear_site_cookies(clean_domain.clone()).await;

    // 2. Clear LocalStorage and IndexedDB files across all profiles
    let home = std::env::var("HOME").map_err(|e| e.to_string())?;
    let data_dir = std::path::Path::new(&home).join(".local/share/yab");
    let config_dir = std::path::Path::new(&home).join(".config/yab");

    for base in &[data_dir, config_dir] {
        let ls_dir = base.join("localstorage");
        if ls_dir.exists() {
            if let Ok(entries) = std::fs::read_dir(&ls_dir) {
                for entry in entries.flatten() {
                    let fname = entry.file_name().to_string_lossy().to_string();
                    if fname.contains(&clean_domain) && fname.ends_with(".localstorage") {
                        let _ = std::fs::remove_file(entry.path());
                    }
                }
            }
        }

        let idb_dir = base.join("databases/indexeddb/v1");
        if idb_dir.exists() {
            if let Ok(entries) = std::fs::read_dir(&idb_dir) {
                for entry in entries.flatten() {
                    let origin_name = entry.file_name().to_string_lossy().to_string();
                    if origin_name.contains(&clean_domain) {
                        let _ = std::fs::remove_dir_all(entry.path());
                    }
                }
            }
        }
    }

    Ok(())
}

#[cfg(target_os = "linux")]
const CLIPBOARD_BRIDGE_SCRIPT: &str = r#"
(function() {
    if (!navigator.clipboard || !navigator.clipboard.write) return;
    const origWrite = navigator.clipboard.write.bind(navigator.clipboard);
    navigator.clipboard.write = async function(items) {
        try {
            return await origWrite(items);
        } catch (err) {
            if (Array.isArray(items) && items.length > 0 && window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.vectorClipboard) {
                for (const item of items) {
                    const imgType = (item.types || []).find(t => t.startsWith('image/'));
                    if (imgType) {
                        const blob = await item.getType(imgType);
                        const b64 = await new Promise((resolve, reject) => {
                            const reader = new FileReader();
                            reader.onloadend = () => {
                                const res = reader.result || '';
                                const idx = res.indexOf(',');
                                resolve(idx >= 0 ? res.slice(idx + 1) : res);
                            };
                            reader.onerror = reject;
                            reader.readAsDataURL(blob);
                        });
                        window.webkit.messageHandlers.vectorClipboard.postMessage(JSON.stringify({
                            action: 'copyImage',
                            mimeType: imgType,
                            data: b64
                        }));
                        return;
                    }
                }
            }
            throw err;
        }
    };
})();

(function() {
    function handleBlobDownload(a) {
        if (!a || !a.hasAttribute('download')) return false;
        const href = a.getAttribute('href') || a.href || '';
        if (!href.startsWith('blob:') && !href.startsWith('data:')) return false;
        if (!window.webkit || !window.webkit.messageHandlers || !window.webkit.messageHandlers.vectorClipboard) return false;

        const filename = a.getAttribute('download') || 'download';
        fetch(href)
            .then(r => r.blob())
            .then(blob => new Promise((resolve, reject) => {
                const reader = new FileReader();
                reader.onloadend = () => {
                    const res = reader.result || '';
                    const idx = res.indexOf(',');
                    resolve(idx >= 0 ? res.slice(idx + 1) : res);
                };
                reader.onerror = reject;
                reader.readAsDataURL(blob);
            }))
            .then(b64 => {
                window.webkit.messageHandlers.vectorClipboard.postMessage(JSON.stringify({
                    action: 'saveFile',
                    filename: filename,
                    data: b64
                }));
            })
            .catch(err => console.error('[YAB Download Bridge] Failed:', err));
        return true;
    }

    const origClick = HTMLAnchorElement.prototype.click;
    HTMLAnchorElement.prototype.click = function() {
        if (handleBlobDownload(this)) return;
        return origClick.apply(this, arguments);
    };

    document.addEventListener('click', function(e) {
        const a = e.target && e.target.closest ? e.target.closest('a[download]') : null;
        if (a && handleBlobDownload(a)) {
            e.preventDefault();
            e.stopPropagation();
        }
    }, true);
})();
"#;

#[cfg(target_os = "linux")]
pub fn setup_clipboard_bridge(
    ucm: &webkit2gtk::UserContentManager,
    wv: Option<&webkit2gtk::WebView>,
) {
    use gdk::gdk_pixbuf::prelude::PixbufLoaderExt;
    use gtk::prelude::*;
    use webkit2gtk::{
        UserContentInjectedFrames, UserContentManagerExt, UserScript, UserScriptInjectionTime,
        WebViewExt,
    };

    let wv_opt = wv.cloned();
    ucm.register_script_message_handler("vectorClipboard");
    ucm.connect_script_message_received(Some("vectorClipboard"), move |_manager, js_result| {
        let raw = js_result
            .js_value()
            .map(|v| v.to_string())
            .unwrap_or_default();
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
            let action = val.get("action").and_then(|a| a.as_str()).unwrap_or("");
            if action == "copyImage" {
                if let Some(b64) = val.get("data").and_then(|d| d.as_str()) {
                    let bytes = glib::base64_decode(b64);
                    let loader = gdk::gdk_pixbuf::PixbufLoader::new();
                    if loader.write(&bytes).is_ok() && loader.close().is_ok() {
                        if let Some(pixbuf) = loader.pixbuf() {
                            let clipboard = gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD);
                            clipboard.set_image(&pixbuf);
                        }
                    }
                }
            } else if action == "saveFile" {
                if let Some(b64) = val.get("data").and_then(|d| d.as_str()) {
                    let bytes = glib::base64_decode(b64);
                    let suggested = val
                        .get("filename")
                        .and_then(|f| f.as_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or("download.png");

                    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
                    let downloads_dir = std::path::PathBuf::from(home).join("Downloads");

                    let dialog = gtk::FileChooserDialog::with_buttons(
                        Some("Save File"),
                        gtk::Window::NONE,
                        gtk::FileChooserAction::Save,
                        &[
                            ("Cancel", gtk::ResponseType::Cancel),
                            ("Save", gtk::ResponseType::Accept),
                        ],
                    );
                    let _ = dialog.set_current_folder(&downloads_dir);
                    dialog.set_current_name(suggested);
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
                        if let Err(err) = std::fs::write(&path, &bytes) {
                            eprintln!("[YAB Download Bridge] Failed to write file: {}", err);
                        } else if let Some(ref webview) = wv_opt {
                            let filename = path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("file")
                                .to_string();
                            let msg = format!("Downloaded: {}", filename).replace('\'', "\\'");
                            let js = format!(
                                "(()=>{{let t=document.createElement('div');t.textContent='{}';t.style.cssText='position:fixed;bottom:24px;left:50%;transform:translateX(-50%);background:#1f2937;color:#fff;padding:10px 20px;border-radius:8px;font-family:sans-serif;font-size:14px;box-shadow:0 4px 12px rgba(0,0,0,0.3);z-index:2147483647;pointer-events:none;transition:opacity 0.3s;';document.body.appendChild(t);setTimeout(()=>{{t.style.opacity='0';setTimeout(()=>t.remove(),300);}},2500);}})();",
                                msg
                            );
                            webview.evaluate_javascript(&js, None, None, None::<&webkit2gtk::gio::Cancellable>, |_| {});
                        }
                    }
                }
            }
        }
    });

    let script = UserScript::new(
        CLIPBOARD_BRIDGE_SCRIPT,
        UserContentInjectedFrames::AllFrames,
        UserScriptInjectionTime::Start,
        &[],
        &[],
    );
    ucm.add_script(&script);
}

#[cfg(target_os = "linux")]
fn setup_pwa_downloads(wv: &webkit2gtk::WebView) {
    use gtk::prelude::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use webkit2gtk::{DownloadExt, WebContextExt, WebViewExt};

    static CONNECTED: AtomicBool = AtomicBool::new(false);
    if CONNECTED.swap(true, Ordering::SeqCst) {
        return;
    }

    if let Some(ctx) = wv.context() {
        ctx.connect_download_started(move |_ctx, download| {
            use webkit2gtk::URIRequestExt;

            let download_url = download
                .request()
                .and_then(|r| r.uri())
                .map(|u| u.to_string())
                .unwrap_or_default();

            let suggested = download_url
                .split('?')
                .next()
                .and_then(|p| p.rsplit('/').next())
                .filter(|s| !s.is_empty() && !s.starts_with("blob:") && !s.starts_with("data:"))
                .unwrap_or("download.png")
                .to_string();

            let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
            let downloads_dir = std::path::PathBuf::from(home).join("Downloads");

            let dialog = gtk::FileChooserDialog::with_buttons(
                Some("Save File"),
                gtk::Window::NONE,
                gtk::FileChooserAction::Save,
                &[
                    ("Cancel", gtk::ResponseType::Cancel),
                    ("Save", gtk::ResponseType::Accept),
                ],
            );
            let _ = dialog.set_current_folder(&downloads_dir);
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

                        if let Err(err) = result {
                            eprintln!("[PWA Download] Failed: {}", err);
                        }
                    });
                }
            }
        });
    }
}

#[cfg(target_os = "linux")]
fn setup_pwa_script_dialogs(wv: &webkit2gtk::WebView) {
    use gtk::prelude::*;
    use webkit2gtk::{ScriptDialogType, WebViewExt};

    wv.connect_script_dialog(move |_wv, dialog| {
        let msg = dialog.message().map(|s| s.to_string()).unwrap_or_default();
        match dialog.dialog_type() {
            ScriptDialogType::Alert => {
                let md = gtk::MessageDialog::new(
                    gtk::Window::NONE,
                    gtk::DialogFlags::MODAL,
                    gtk::MessageType::Info,
                    gtk::ButtonsType::Ok,
                    &msg,
                );
                md.run();
                unsafe {
                    md.destroy();
                }
                true
            }
            ScriptDialogType::Confirm | ScriptDialogType::BeforeUnloadConfirm => {
                let md = gtk::MessageDialog::new(
                    gtk::Window::NONE,
                    gtk::DialogFlags::MODAL,
                    gtk::MessageType::Question,
                    gtk::ButtonsType::OkCancel,
                    &msg,
                );
                let resp = md.run();
                unsafe {
                    md.destroy();
                }
                dialog.confirm_set_confirmed(resp == gtk::ResponseType::Ok);
                true
            }
            _ => false,
        }
    });
}