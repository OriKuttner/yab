use std::fs;
use std::path::PathBuf;
use tauri::{AppHandle, WebviewUrl, WebviewWindowBuilder};
use url::Url;

/// Opens a standalone PWA window without browser chrome / overlay.
pub fn open_pwa_window(
    app: &AppHandle,
    target_url: &str,
    title: Option<&str>,
) -> Result<(), String> {
    let parsed_url = Url::parse(target_url).map_err(|e| format!("Invalid PWA URL: {}", e))?;
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let window_label = format!("pwa-{}", timestamp);

    let window_title = title.unwrap_or("Web App");

    let ua = crate::tabs::get_user_agent();
    let _window = WebviewWindowBuilder::new(app, &window_label, WebviewUrl::External(parsed_url))
        .title(window_title)
        .inner_size(1024.0, 768.0)
        .resizable(true)
        .decorations(true)
        .user_agent(&ua)
        .build()
        .map_err(|e| format!("Failed to create PWA window: {}", e))?;

    Ok(())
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

    logPwa('PWA injection script executing for: ' + window.location.href);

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
    function dispatchPrompt() {
        const manifestLink = document.querySelector('link[rel="manifest"]');
        if (!manifestLink) {
            logPwa('dispatchPrompt: No <link rel="manifest"> found in DOM for ' + window.location.href);
            return;
        }

        logPwa('dispatchPrompt: Found manifest: ' + manifestLink.href + ', dispatching beforeinstallprompt event');
        const event = new window.BeforeInstallPromptEvent();
        lastEvent = event;
        window.dispatchEvent(event);

        if (typeof window.onbeforeinstallprompt === 'function') {
            logPwa('Calling window.onbeforeinstallprompt handler');
            try { window.onbeforeinstallprompt(event); } catch(e) { logPwa('Error in onbeforeinstallprompt', e); }
        }
        // If we are in the main browser window (not standalone) and not running installed app,
        // ensure stale localStorage flags do not hide the install button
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

    // Intercept future addEventListener calls for beforeinstallprompt in case SPA registers later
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

    // Dispatch as soon as DOM is ready, and also on load event, plus a delayed check for SPAs
    if (document.readyState === 'loading') {
        document.addEventListener('DOMContentLoaded', dispatchPrompt);
    } else {
        dispatchPrompt();
    }
    window.addEventListener('load', dispatchPrompt);
    setTimeout(dispatchPrompt, 500);
    setTimeout(dispatchPrompt, 1500);
    setTimeout(dispatchPrompt, 3000);
})();
"#;