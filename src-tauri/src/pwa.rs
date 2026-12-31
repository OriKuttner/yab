use std::fs;
use std::path::PathBuf;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};
use url::Url;

static PWA_PROFILES: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, String>>> =
    std::sync::OnceLock::new();

pub fn get_window_title_by_profile(app: &AppHandle, profile: &str) -> Option<String> {
    let map = PWA_PROFILES.get()?.lock().ok()?;
    let label = map.get(profile)?;
    let win = app.get_webview_window(label)?;
    win.title().ok()
}

pub fn list_open_windows(app: &AppHandle) -> Vec<(String, String, String)> {
    let Some(lock) = PWA_PROFILES.get() else {
        return Vec::new();
    };
    let Ok(map) = lock.lock() else {
        return Vec::new();
    };
    map.iter()
        .filter_map(|(profile, label)| {
            let win = app.get_webview_window(label)?;
            let title = win.title().ok()?;
            Some((profile.clone(), title, label.clone()))
        })
        .collect()
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct PwaWindowInfo {
    pub url: String,
    pub title: Option<String>,
    pub dynamic_title: bool,
    pub profile: Option<String>,
}

static OPEN_PWA_WINDOWS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, PwaWindowInfo>>> =
    std::sync::OnceLock::new();

fn pwa_restart_file_path() -> std::path::PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    std::path::PathBuf::from(home).join(".config").join("yab").join("restart_pwas.json")
}

fn log_pwa_restart(msg: &str) {
    use std::io::Write;
    eprintln!("{}", msg);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("/tmp/yab-pwa-restart.log")
    {
        let _ = writeln!(f, "{}", msg);
    }
}

pub fn save_open_pwa_windows_for_restart() {
    let map = OPEN_PWA_WINDOWS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    if let Ok(guard) = map.lock() {
        let list: Vec<PwaWindowInfo> = guard.values().cloned().collect();
        log_pwa_restart(&format!("[PWA Restart] Saving {} open PWA window(s)", list.len()));
        if !list.is_empty() {
            let path = pwa_restart_file_path();
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Ok(json) = serde_json::to_string(&list) {
                if let Err(e) = std::fs::write(&path, json) {
                    log_pwa_restart(&format!("[PWA Restart] Failed to write {:?}: {}", path, e));
                }
            }
        }
    }
}

pub fn restore_open_pwa_windows_after_restart(app: &AppHandle) -> bool {
    let path = pwa_restart_file_path();
    if !path.exists() {
        return false;
    }
    let content = match std::fs::read_to_string(&path) {
        Ok(c) => c,
        Err(e) => {
            log_pwa_restart(&format!("[PWA Restart] Failed to read {:?}: {}", path, e));
            return false;
        }
    };
    let _ = std::fs::remove_file(&path);
    let list: Vec<PwaWindowInfo> = match serde_json::from_str(&content) {
        Ok(l) => l,
        Err(e) => {
            log_pwa_restart(&format!("[PWA Restart] Failed to parse restart_pwas.json: {}", e));
            return false;
        }
    };
    log_pwa_restart(&format!("[PWA Restart] Restoring {} PWA window(s)", list.len()));
    if list.is_empty() {
        return false;
    }
    for info in list {
        log_pwa_restart(&format!("[PWA Restart] Reopening PWA: url={}, profile={:?}", info.url, info.profile));
        if let Err(e) = open_pwa_window(
            app,
            &info.url,
            info.title.as_deref(),
            info.dynamic_title,
            info.profile.as_deref(),
        ) {
            log_pwa_restart(&format!("[PWA Restart] Failed to reopen {}: {}", info.url, e));
        }
    }
    true
}

/// Opens a standalone PWA window without browser chrome / overlay.
pub fn open_pwa_window(
    app: &AppHandle,
    target_url: &str,
    title: Option<&str>,
    dynamic_title: bool,
    profile: Option<&str>,
) -> Result<(), String> {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    target_url.hash(&mut hasher);
    profile.hash(&mut hasher);
    let window_label = format!("pwa-{:x}", hasher.finish());

    if let Some(p) = profile {
        let map = PWA_PROFILES.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
        if let Ok(mut guard) = map.lock() {
            guard.insert(p.to_string(), window_label.clone());
        }
    }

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
    let saved_state = load_pwa_window_state(&window_label);
    let (init_w, init_h) = saved_state
        .map(|(_, _, w, h)| (w.max(320) as f64, h.max(240) as f64))
        .unwrap_or((1024.0, 768.0));

    let mut builder = WebviewWindowBuilder::new(app, &window_label, WebviewUrl::External(parsed_url))
        .title(initial_title)
        .inner_size(init_w, init_h)
        .resizable(true)
        .decorations(true)
        .user_agent(&ua)
        .initialization_script(crate::tabs::RTL_SHIFT_ARROW_SCRIPT);

    if let Some((x, y, _, _)) = saved_state {
        builder = builder.position(x as f64, y as f64);
    }

    if let Some(prof) = profile {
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

    {
        let map = OPEN_PWA_WINDOWS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
        if let Ok(mut guard) = map.lock() {
            guard.insert(
                window_label.clone(),
                PwaWindowInfo {
                    url: target_url.to_string(),
                    title: title.map(|s| s.to_string()),
                    dynamic_title,
                    profile: profile.map(|s| s.to_string()),
                },
            );
        }
        let label_for_destroy = window_label.clone();
        let win_for_focus = window.clone();
        window.on_window_event(move |event| {
            match event {
                tauri::WindowEvent::Destroyed => {
                    let map = OPEN_PWA_WINDOWS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
                    if let Ok(mut guard) = map.lock() {
                        guard.remove(&label_for_destroy);
                    }
                }
                tauri::WindowEvent::Focused(true) => {
                    let current_url = win_for_focus.url().ok().map(|u| u.to_string());
                    let profile = OPEN_PWA_WINDOWS
                        .get()
                        .and_then(|m| m.lock().ok())
                        .and_then(|guard| guard.get(&label_for_destroy).and_then(|info| info.profile.clone()))
                        .or_else(|| Some("default".to_string()));
                    crate::help_chat::update_active_window_context(
                        win_for_focus.app_handle(),
                        "pwa",
                        current_url,
                        profile,
                        Some(label_for_destroy.clone()),
                    );
                }
                _ => {}
            }
        });
    }

    #[cfg(target_os = "linux")]
    {
        use gtk::prelude::*;
        if let Ok(gtk_win) = window.gtk_window() {
            if let Some(icon_path) = find_pwa_icon_path(title, target_url) {
                let _ = gtk_win.set_icon_from_file(&icon_path);
            }

            let label_for_save = window_label.clone();
            gtk_win.connect_delete_event(move |w, _| {
                let (x, y) = w.position();
                let (width, height) = w.size();
                save_pwa_window_state(&label_for_save, x, y, width, height);
                glib::Propagation::Proceed
            });

            let win_for_keys = window.clone();
            gtk_win.connect_key_press_event(move |_w, event| {
                handle_pwa_key_press(&win_for_keys, event)
            });
        }

        use webkit2gtk::{SettingsExt, WebContextExt, WebViewExt};
        let win = window.clone();
        let app_for_policy = app.clone();
        let app_for_ctx = app.clone();
        let pwa_host = Url::parse(target_url)
            .ok()
            .and_then(|u| u.host_str().map(|h| h.to_string()));
        let has_explicit_title = title.is_some();
        let profile_for_title = profile.map(|s| s.to_string());
        let _ = window.with_webview(move |platform_webview| {
            let wv = platform_webview.inner();

            // Enable developer tools (Inspect Element, F12, Ctrl+Shift+I)
            if let Some(settings) = WebViewExt::settings(&wv) {
                settings.set_enable_developer_extras(true);
                settings.set_javascript_can_open_windows_automatically(true);
                settings.set_enable_media_stream(true);
            }

            wv.connect_load_failed(move |webview, _load_event, failing_uri, error| {
                let raw_err = error.message().to_string();
                let err_lower = raw_err.to_lowercase();

                if err_lower.contains("cancelled")
                    || err_lower.contains("interrupted by policy change")
                    || err_lower.contains("frame load interrupted")
                    || err_lower.contains("plugin will handle load")
                {
                    return false;
                }

                let html = crate::tabs::build_error_page_html(failing_uri, &raw_err, true);
                webview.load_alternate_html(&html, failing_uri, None);
                true
            });

            if let Some(ucm) = WebViewExt::user_content_manager(&wv) {
                setup_pwa_standalone_spoof(&ucm);
                setup_clipboard_bridge(&ucm, Some(&wv));
                setup_editor_shortcuts(&ucm);
                setup_pwa_credentials(&ucm, &wv);
            }

            if let Ok(gtk_win_for_fav) = win.gtk_window() {
                if let Some(ctx) = wv.context() {
                    ctx.set_favicon_database_directory(None);
                }
                wv.connect_favicon_notify(move |v| {
                    if let Some(surface) = v.favicon() {
                        let w = unsafe {
                            gdk::cairo::ffi::cairo_image_surface_get_width(surface.to_raw_none())
                        };
                        let h = unsafe {
                            gdk::cairo::ffi::cairo_image_surface_get_height(surface.to_raw_none())
                        };
                        if w > 0 && h > 0 {
                            if let Some(pixbuf) = gdk::pixbuf_get_from_surface(&surface, 0, 0, w, h) {
                                gtk_win_for_fav.set_icon(Some(&pixbuf));
                            }
                        }
                    }
                });
            }

            setup_pwa_downloads(&wv);
            setup_pwa_script_dialogs(&wv);
            setup_new_window_policy(&wv, &app_for_policy, pwa_host);
            setup_permissions(&wv);
            setup_pwa_context_menu(&wv, &app_for_ctx);

            // Route key press events directly from the webview to handle_pwa_key_press
            let win_for_pwa_keys = win.clone();
            wv.connect_key_press_event(move |_wv, event| {
                handle_pwa_key_press(&win_for_pwa_keys, event)
            });

            if !has_explicit_title || dynamic_title {
                let win_clone = win.clone();
                wv.connect_title_notify(move |v| {
                    if let Some(t) = v.title() {
                        if !t.is_empty() {
                            let _ = win_clone.set_title(&t);
                            crate::mcp::emit_event(
                                "title_changed",
                                serde_json::json!({
                                    "profile": profile_for_title,
                                    "title": t.as_str(),
                                }),
                            );
                        }
                    }
                });
            }
        });
    }

    let profile_for_close = profile.map(|s| s.to_string());
    window.on_window_event(move |event| {
        if matches!(event, tauri::WindowEvent::Destroyed) {
            crate::mcp::emit_event(
                "window_closed",
                serde_json::json!({
                    "profile": profile_for_close,
                }),
            );
        }
    });

    crate::mcp::emit_event(
        "window_opened",
        serde_json::json!({
            "profile": profile,
            "title": window.title().unwrap_or_default(),
            "url": target_url,
        }),
    );

    Ok(())
}

fn pwa_window_state_path() -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    Some(PathBuf::from(home).join(".config").join("yab").join("pwa-window-state.json"))
}

fn load_pwa_window_state(label: &str) -> Option<(i32, i32, i32, i32)> {
    let path = pwa_window_state_path()?;
    let data = fs::read_to_string(path).ok()?;
    let map: std::collections::HashMap<String, (i32, i32, i32, i32)> =
        serde_json::from_str(&data).ok()?;
    map.get(label).copied()
}

fn save_pwa_window_state(label: &str, x: i32, y: i32, w: i32, h: i32) {
    let Some(path) = pwa_window_state_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let mut map: std::collections::HashMap<String, (i32, i32, i32, i32)> = fs::read_to_string(&path)
        .ok()
        .and_then(|d| serde_json::from_str(&d).ok())
        .unwrap_or_default();
    map.insert(label.to_string(), (x, y, w, h));
    if let Ok(json) = serde_json::to_string_pretty(&map) {
        let _ = fs::write(path, json);
    }
}

fn find_pwa_icon_path(title: Option<&str>, target_url: &str) -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    let icons_dir = PathBuf::from(home).join(".local/share/yab/pwa-icons");
    if !icons_dir.exists() {
        return None;
    }

    let sanitize = |s: &str| -> String {
        let out: String = s
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
            .collect();
        out.trim_matches('-').to_string()
    };

    let mut candidates = Vec::new();
    if let Some(t) = title {
        let s = sanitize(t);
        if !s.is_empty() {
            candidates.push(format!("yab-pwa-{}", s));
        }
    }
    if let Some(host) = Url::parse(target_url).ok().and_then(|u| u.host_str().map(|h| h.to_string())) {
        let s = sanitize(&host);
        if !s.is_empty() {
            candidates.push(format!("yab-pwa-{}", s));
        }
    }

    for stem in candidates {
        for ext in ["png", "svg", "ico", "webp"] {
            let p = icons_dir.join(format!("{}.{}", stem, ext));
            if p.exists() {
                return Some(p);
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn setup_pwa_standalone_spoof(ucm: &webkit2gtk::UserContentManager) {
    use webkit2gtk::{
        UserContentInjectedFrames, UserContentManagerExt, UserScript, UserScriptInjectionTime,
    };

    const STANDALONE_SPOOF_JS: &str = r#"(function() {
        try {
            Object.defineProperty(window.navigator, 'standalone', {
                get: function() { return true; },
                configurable: true
            });
        } catch (_) {}
        try {
            const origMatchMedia = window.matchMedia.bind(window);
            window.matchMedia = function(query) {
                if (typeof query === 'string' && /display-mode\s*:\s*standalone/i.test(query)) {
                    return {
                        matches: true,
                        media: query,
                        onchange: null,
                        addListener: function() {},
                        removeListener: function() {},
                        addEventListener: function() {},
                        removeEventListener: function() {},
                        dispatchEvent: function() { return false; }
                    };
                }
                return origMatchMedia(query);
            };
        } catch (_) {}
    })();"#;

    let script = UserScript::new(
        STANDALONE_SPOOF_JS,
        UserContentInjectedFrames::AllFrames,
        UserScriptInjectionTime::Start,
        &[],
        &[],
    );
    ucm.add_script(&script);
}

#[cfg(target_os = "linux")]
pub(crate) fn setup_new_window_policy(
    wv: &webkit2gtk::WebView,
    app: &AppHandle,
    pwa_host: Option<String>,
) {
    use glib::object::Cast;
    use tauri::Emitter;
    use webkit2gtk::{NavigationPolicyDecisionExt, PolicyDecisionExt, URIRequestExt, WebViewExt};

    let app_for_policy = app.clone();
    wv.connect_decide_policy(move |webview, decision, decision_type| {
        if decision_type != webkit2gtk::PolicyDecisionType::NewWindowAction {
            return false;
        }
        let Some(nav_decision) = decision.downcast_ref::<webkit2gtk::NavigationPolicyDecision>() else {
            return false;
        };
        let Some(nav_action) = nav_decision.navigation_action() else {
            return false;
        };
        let Some(uri) = nav_action.request().and_then(|req| req.uri()) else {
            return false;
        };
        let url_str = uri.to_string();
        if url_str.is_empty() {
            return false;
        }

        let target_host = Url::parse(&url_str)
            .ok()
            .and_then(|u| u.host_str().map(|h| h.to_string()));
        let is_same_host = match (&pwa_host, &target_host) {
            (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
            _ => false,
        };

        if is_same_host {
            webview.load_uri(&url_str);
        } else if let Some(overlay) = app_for_policy.get_webview_window("overlay") {
            let is_ctrl_or_middle =
                (nav_action.modifiers() & gdk::ModifierType::CONTROL_MASK.bits()) != 0
                    || nav_action.mouse_button() == 2;
            let _ = overlay.emit(
                "open-url-in-new-tab",
                serde_json::json!({
                    "url": url_str,
                    "background": is_ctrl_or_middle,
                }),
            );
        } else {
            let _ = std::process::Command::new("xdg-open").arg(&url_str).spawn();
        }

        decision.ignore();
        true
    });

    wv.connect_create(move |_webview, nav_action| {
        if let Some(uri) = nav_action.request().and_then(|req| req.uri()) {
            let url_str = uri.to_string();
            if !url_str.is_empty() {
                let _ = std::process::Command::new("xdg-open").arg(&url_str).spawn();
            }
        }
        None
    });
}

#[cfg(target_os = "linux")]
fn setup_pwa_context_menu(wv: &webkit2gtk::WebView, app: &AppHandle) {
    use tauri::Emitter;
    use webkit2gtk::{
        ContextMenuExt, ContextMenuItem, HitTestResultExt, WebViewExt,
    };

    let app_for_ctx = app.clone();
    wv.connect_context_menu(move |webview, context_menu, _event, hit_test| {
        let open_in_browser = |app_handle: &AppHandle, target: &str| {
            if let Some(overlay) = app_handle.get_webview_window("overlay") {
                let _ = overlay.emit(
                    "open-url-in-new-tab",
                    serde_json::json!({
                        "url": target,
                        "background": false,
                    }),
                );
            } else {
                let _ = std::process::Command::new("xdg-open").arg(target).spawn();
            }
        };

        if hit_test.context_is_link() {
            if let Some(link_uri) = hit_test.link_uri() {
                let link_str = link_uri.to_string();
                let action = webkit2gtk::gio::SimpleAction::new("open-link-browser", None);
                let app_clone = app_for_ctx.clone();
                action.connect_activate(move |_, _| {
                    open_in_browser(&app_clone, &link_str);
                });
                context_menu.append(&ContextMenuItem::new_separator());
                context_menu.append(&ContextMenuItem::from_gaction(
                    &action,
                    "Open link in browser",
                    None,
                ));
            }
        }

        if let Some(page_uri) = webview.uri() {
            let page_str = page_uri.to_string();
            if !page_str.is_empty() {
                let action = webkit2gtk::gio::SimpleAction::new("open-page-browser", None);
                let app_clone = app_for_ctx.clone();
                action.connect_activate(move |_, _| {
                    open_in_browser(&app_clone, &page_str);
                });
                context_menu.append(&ContextMenuItem::new_separator());
                context_menu.append(&ContextMenuItem::from_gaction(
                    &action,
                    "Open page in browser",
                    None,
                ));
            }
        }

        let version = app_for_ctx.package_info().version.to_string();
        let version_action = webkit2gtk::gio::SimpleAction::new("about-vector-version", None);
        version_action.set_enabled(false);
        context_menu.append(&ContextMenuItem::new_separator());
        context_menu.append(&ContextMenuItem::from_gaction(
            &version_action,
            &format!("Vector browser v{}", version),
            None,
        ));

        false
    });
}

#[cfg(target_os = "linux")]
pub(crate) fn setup_permissions(wv: &webkit2gtk::WebView) {
    use glib::object::Cast;
    use gtk::prelude::*;
    use webkit2gtk::{PermissionRequestExt, UserMediaPermissionRequestExt, WebViewExt};

    wv.connect_permission_request(move |webview, request| {
        let (perm_type, perm_label) = if request.is::<webkit2gtk::GeolocationPermissionRequest>() {
            ("geolocation", "Location")
        } else if request.is::<webkit2gtk::NotificationPermissionRequest>() {
            ("notifications", "Notifications")
        } else if request.is::<webkit2gtk::UserMediaPermissionRequest>() {
            if let Some(um) = request.downcast_ref::<webkit2gtk::UserMediaPermissionRequest>() {
                if um.is_for_audio_device() && um.is_for_video_device() {
                    ("camera_and_microphone", "Camera and Microphone")
                } else if um.is_for_video_device() {
                    ("camera", "Camera")
                } else {
                    ("microphone", "Microphone")
                }
            } else {
                ("media", "Camera/Microphone")
            }
        } else {
            ("site_permission", "Site Permission")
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

        let saved: Option<String> = crate::db::with_db(|conn| {
            let mut stmt = conn
                .prepare("SELECT decision FROM site_permissions WHERE origin = ?1 AND permission_type = ?2")
                .map_err(|e| e.to_string())?;
            let mut rows = stmt
                .query(rusqlite::params![origin, perm_type])
                .map_err(|e| e.to_string())?;
            if let Some(row) = rows.next().map_err(|e| e.to_string())? {
                Ok(Some(row.get::<_, String>(0).map_err(|e| e.to_string())?))
            } else {
                Ok(None)
            }
        })
        .unwrap_or(None);

        if let Some(decision) = saved {
            if decision == "allow" {
                request.allow();
            } else {
                request.deny();
            }
            return true;
        }

        let parent = webview
            .toplevel()
            .and_then(|w| w.downcast::<gtk::Window>().ok());
        let dialog = gtk::MessageDialog::new(
            parent.as_ref(),
            gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
            gtk::MessageType::Question,
            gtk::ButtonsType::None,
            &format!("{} wants to access your {}", origin, perm_label),
        );
        dialog.add_button("Deny", gtk::ResponseType::Reject);
        dialog.add_button("Allow", gtk::ResponseType::Accept);
        dialog.set_default_response(gtk::ResponseType::Accept);

        let response = dialog.run();
        unsafe {
            dialog.destroy();
        }

        let decision_str = if response == gtk::ResponseType::Accept {
            request.allow();
            "allow"
        } else {
            request.deny();
            "deny"
        };

        let _ = crate::db::with_db(|conn| {
            conn.execute(
                "INSERT OR REPLACE INTO site_permissions (origin, permission_type, decision) VALUES (?1, ?2, ?3)",
                rusqlite::params![origin, perm_type, decision_str],
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        });

        true
    });
}

#[cfg(target_os = "linux")]
fn setup_pwa_credentials(ucm: &webkit2gtk::UserContentManager, wv: &webkit2gtk::WebView) {
    use glib::object::Cast;
    use gtk::prelude::*;
    use webkit2gtk::{
        UserContentInjectedFrames, UserContentManagerExt, UserScript, UserScriptInjectionTime,
        WebViewExt,
    };

    const PWA_CRED_SCRIPT: &str = r#"(function() {
        if (window.__yabPwaCredsInit) return;
        window.__yabPwaCredsInit = true;
        function post(payload) {
            try {
                if (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.vectorCredentials) {
                    window.webkit.messageHandlers.vectorCredentials.postMessage(JSON.stringify(payload));
                }
            } catch (_) {}
        }
        function findUserInput(form) {
            return form.querySelector('input[type="email"], input[type="text"], input[name*="user" i], input[name*="mail" i], input[autocomplete="username"]');
        }
        document.addEventListener('submit', function(e) {
            const form = e.target;
            if (!form || !form.querySelector) return;
            const passEl = form.querySelector('input[type="password"]');
            if (!passEl || !passEl.value) return;
            const userEl = findUserInput(form);
            post({ type: 'form_submit', username: userEl ? userEl.value : '', password: passEl.value });
        }, true);
        let detected = false;
        function checkForm() {
            if (detected) return;
            if (document.querySelector('input[type="password"]')) {
                detected = true;
                post({ type: 'login_form_detected' });
            }
        }
        if (document.readyState === 'loading') {
            document.addEventListener('DOMContentLoaded', checkForm, { once: true });
        } else {
            checkForm();
        }
    })();"#;

    let script = UserScript::new(
        PWA_CRED_SCRIPT,
        UserContentInjectedFrames::TopFrame,
        UserScriptInjectionTime::End,
        &[],
        &[],
    );
    ucm.add_script(&script);
    ucm.register_script_message_handler("vectorCredentials");

    let wv_weak = glib::object::ObjectExt::downgrade(wv);
    ucm.connect_script_message_received(Some("vectorCredentials"), move |_ucm, js_result| {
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
        let Ok(msg) = serde_json::from_str::<serde_json::Value>(&raw_json) else {
            return;
        };
        let msg_type = msg.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let store = crate::credentials::HybridCredentialsStore::new();

        match msg_type {
            "form_submit" => {
                let username = msg
                    .get("username")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let password = msg
                    .get("password")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if username.is_empty() || password.is_empty() {
                    return;
                }
                if store.has_exact_credential(&origin, &username, &password) {
                    return;
                }
                let parent = wv_ref
                    .toplevel()
                    .and_then(|w| w.downcast::<gtk::Window>().ok());
                let dialog = gtk::MessageDialog::new(
                    parent.as_ref(),
                    gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
                    gtk::MessageType::Question,
                    gtk::ButtonsType::None,
                    &format!("Save password for {} on {}?", username, host),
                );
                dialog.add_button("Never", gtk::ResponseType::Reject);
                dialog.add_button("Save", gtk::ResponseType::Accept);
                dialog.set_default_response(gtk::ResponseType::Accept);
                let resp = dialog.run();
                unsafe {
                    dialog.destroy();
                }
                if resp == gtk::ResponseType::Accept {
                    let _ = store.save(&origin, &username, &password);
                }
            }
            "login_form_detected" => {
                let Ok(saved_list) = store.get_all_for_origin(&origin) else {
                    return;
                };
                if saved_list.is_empty() {
                    return;
                }
                let cred = if saved_list.len() == 1 {
                    saved_list[0].clone()
                } else {
                    let parent = wv_ref
                        .toplevel()
                        .and_then(|w| w.downcast::<gtk::Window>().ok());
                    let dialog = gtk::Dialog::new();
                    dialog.set_decorated(false);
                    if let Some(p) = parent.as_ref() {
                        dialog.set_transient_for(Some(p));
                    }
                    dialog.set_modal(true);
                    dialog.set_destroy_with_parent(true);
                    dialog.set_default_size(280, -1);

                    let provider = gtk::CssProvider::new();
                    let _ = provider.load_from_data(
                        b"dialog { background-color: #ffffff; border: 1px solid #cbd5e1; border-radius: 10px; }
                          label.acc-title { color: #64748b; font-size: 12px; margin-bottom: 4px; }
                          button.acc-btn { background: #f8fafc; color: #0f172a; border: 1px solid #e2e8f0; border-radius: 6px; padding: 8px 12px; }
                          button.acc-btn:hover { background: #e2e8f0; }",
                    );
                    if let Some(screen) = gtk::prelude::WidgetExt::screen(&dialog) {
                        gtk::StyleContext::add_provider_for_screen(
                            &screen,
                            &provider,
                            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
                        );
                    }

                    let vbox = gtk::Box::new(gtk::Orientation::Vertical, 6);
                    vbox.set_margin_top(12);
                    vbox.set_margin_bottom(12);
                    vbox.set_margin_start(12);
                    vbox.set_margin_end(12);

                    let title_lbl = gtk::Label::new(Some(&format!("Sign in to {}", host)));
                    title_lbl.style_context().add_class("acc-title");
                    title_lbl.set_halign(gtk::Align::Start);
                    vbox.pack_start(&title_lbl, false, false, 0);

                    for (idx, item) in saved_list.iter().enumerate() {
                        let btn = gtk::Button::with_label(&item.username);
                        btn.style_context().add_class("acc-btn");
                        let dlg_ref = dialog.clone();
                        btn.connect_clicked(move |_| {
                            dlg_ref.response(gtk::ResponseType::Other(idx as u16));
                        });
                        vbox.pack_start(&btn, false, false, 0);
                    }
                    dialog.content_area().add(&vbox);
                    dialog.show_all();
                    let resp = dialog.run();
                    unsafe {
                        dialog.destroy();
                    }
                    match resp {
                        gtk::ResponseType::Other(idx) if (idx as usize) < saved_list.len() => {
                            saved_list[idx as usize].clone()
                        }
                        _ => return,
                    }
                };
                let u_json = serde_json::to_string(&cred.username).unwrap_or_default();
                let p_json = serde_json::to_string(&cred.password).unwrap_or_default();
                let js = format!(
                    r#"(function() {{
                        const passEl = document.querySelector('input[type="password"]');
                        if (!passEl) return;
                        const form = passEl.form || document;
                        const userEl = form.querySelector('input[type="email"], input[type="text"], input[name*="user" i], input[name*="mail" i], input[autocomplete="username"]');
                        function setVal(el, val) {{
                            const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
                            setter.call(el, val);
                            el.dispatchEvent(new Event('input', {{ bubbles: true }}));
                            el.dispatchEvent(new Event('change', {{ bubbles: true }}));
                        }}
                        if (userEl && !userEl.value) setVal(userEl, {u});
                        if (!passEl.value) setVal(passEl, {p});
                    }})();"#,
                    u = u_json,
                    p = p_json
                );
                wv_ref.evaluate_javascript(
                    &js,
                    None,
                    None,
                    None::<&webkit2gtk::gio::Cancellable>,
                    |_| (),
                );
            }
            _ => {}
        }
    });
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

    // F1 - Open Help & Daphy Chat window
    if !is_ctrl && !is_alt && !is_shift && keyval == keys::F1 {
        let current_url = win.url().ok().map(|u| u.to_string());
        let profile = OPEN_PWA_WINDOWS
            .get()
            .and_then(|m| m.lock().ok())
            .and_then(|guard| guard.get(win.label()).and_then(|info| info.profile.clone()))
            .or_else(|| Some("default".to_string()));
        crate::help_chat::open_help_chat_window(
            win.app_handle(),
            "pwa",
            current_url,
            profile,
            Some(win.label().to_string()),
        );
        return glib::Propagation::Stop;
    }

    // F2 - Rename window title
    if !is_ctrl && !is_alt && !is_shift && keyval == keys::F2 {
        use gtk::prelude::*;
        let parent = win.gtk_window().ok();
        let dialog = gtk::Dialog::with_buttons(
            Some("Rename Window"),
            parent.as_ref(),
            gtk::DialogFlags::DESTROY_WITH_PARENT | gtk::DialogFlags::MODAL,
            &[
                ("Cancel", gtk::ResponseType::Cancel),
                ("OK", gtk::ResponseType::Ok),
            ],
        );
        let entry = gtk::Entry::new();
        entry.set_margin_start(12);
        entry.set_margin_end(12);
        entry.set_margin_top(10);
        entry.set_margin_bottom(10);
        if let Ok(current_title) = win.title() {
            entry.set_text(&current_title);
        }
        entry.set_activates_default(true);
        dialog.content_area().add(&entry);
        dialog.set_default_size(320, -1);
        dialog.set_default_response(gtk::ResponseType::Ok);
        dialog.show_all();

        let win_clone = win.clone();
        dialog.connect_response(move |d, resp| {
            if resp == gtk::ResponseType::Ok {
                let new_title = entry.text();
                if !new_title.is_empty() {
                    let _ = win_clone.set_title(&new_title);
                }
            }
            d.close();
        });
        return glib::Propagation::Stop;
    }

    // F5 / Ctrl+R - Reload
    if (!is_ctrl && !is_alt && keyval == keys::F5)
        || (is_ctrl && !is_shift && !is_alt && matches(&[keys::r, keys::R], &[27]))
    {
        let _ = win.with_webview(|platform_webview| {
            platform_webview.inner().reload();
        });
        return glib::Propagation::Stop;
    }

    // Ctrl+Shift+F5 - Check for binary update and restart if updated
    if is_ctrl && is_shift && !is_alt && keyval == keys::F5 {
        crate::check_and_restart_if_updated(win.app_handle().clone());
        return glib::Propagation::Stop;
    }

    // Ctrl+Shift+R / Ctrl+F5 - Hard reload
    if (is_ctrl && is_shift && matches(&[keys::r, keys::R], &[27]))
        || (is_ctrl && !is_shift && keyval == keys::F5)
    {
        let _ = win.with_webview(|platform_webview| {
            platform_webview.inner().reload_bypass_cache();
        });
        return glib::Propagation::Stop;
    }

    const PWA_HELPERS_JS: &str = include_str!("../assets/pwa_helpers.js");

    fn show_zoom_indicator(wv: &webkit2gtk::WebView, zoom: f64) {
        let percent = (zoom * 100.0).round() as i32;
        let js = format!("{}\nwindow.__yabShowZoom({});", PWA_HELPERS_JS, percent);
        wv.evaluate_javascript(&js, None, None, None::<&webkit2gtk::gio::Cancellable>, |_| {});
    }

    // Ctrl + '+' / '=' / KP_Add - Zoom In
    if is_ctrl && !is_alt && matches(&[keys::plus, keys::equal, keys::KP_Add], &[21, 86]) {
        let _ = win.with_webview(|platform_webview| {
            let wv = platform_webview.inner();
            let new_zoom = (wv.zoom_level() + 0.1).min(5.0);
            wv.set_zoom_level(new_zoom);
            show_zoom_indicator(&wv, new_zoom);
        });
        return glib::Propagation::Stop;
    }

    // Ctrl + '-' / '_' / KP_Subtract - Zoom Out
    if is_ctrl && !is_alt && matches(&[keys::minus, keys::underscore, keys::KP_Subtract], &[20, 82]) {
        let _ = win.with_webview(|platform_webview| {
            let wv = platform_webview.inner();
            let new_zoom = (wv.zoom_level() - 0.1).max(0.2);
            wv.set_zoom_level(new_zoom);
            show_zoom_indicator(&wv, new_zoom);
        });
        return glib::Propagation::Stop;
    }

    // Ctrl + '0' - Reset zoom
    if is_ctrl && !is_shift && !is_alt && matches(&[keys::_0, keys::KP_0], &[19, 90]) {
        let _ = win.with_webview(|platform_webview| {
            let wv = platform_webview.inner();
            wv.set_zoom_level(1.0);
            show_zoom_indicator(&wv, 1.0);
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

    // Ctrl + F - Find in page
    if is_ctrl && !is_alt && matches(&[keys::f, keys::F], &[41]) {
        let win_clone = win.clone();
        let _ = win.with_webview(move |platform_webview| {
            use gtk::prelude::*;
            use webkit2gtk::{FindControllerExt, FindOptions, WebViewExt};
            let wv = platform_webview.inner();
            let Some(fc) = wv.find_controller() else {
                return;
            };
            let parent = win_clone.gtk_window().ok();
            let dialog = gtk::Dialog::with_buttons(
                Some("Find in page"),
                parent.as_ref(),
                gtk::DialogFlags::DESTROY_WITH_PARENT,
                &[
                    ("Previous", gtk::ResponseType::Other(1)),
                    ("Next", gtk::ResponseType::Other(2)),
                    ("Close", gtk::ResponseType::Close),
                ],
            );
            let entry = gtk::Entry::new();
            entry.set_activates_default(true);
            dialog.content_area().add(&entry);
            dialog.set_default_response(gtk::ResponseType::Other(2));
            dialog.show_all();

            let fc_changed = fc.clone();
            entry.connect_changed(move |e| {
                let text = e.text();
                if text.is_empty() {
                    fc_changed.search_finish();
                } else {
                    fc_changed.search(
                        &text,
                        (FindOptions::CASE_INSENSITIVE | FindOptions::WRAP_AROUND).bits(),
                        1000,
                    );
                }
            });

            let fc_resp = fc.clone();
            dialog.connect_response(move |d, resp| match resp {
                gtk::ResponseType::Other(1) => fc_resp.search_previous(),
                gtk::ResponseType::Other(2) => fc_resp.search_next(),
                _ => {
                    fc_resp.search_finish();
                    unsafe {
                        d.destroy();
                    }
                }
            });
        });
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
    if (navigator.clipboard && navigator.clipboard.write) {
        const origWrite = navigator.clipboard.write.bind(navigator.clipboard);
        navigator.clipboard.write = async function(items) {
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
            return await origWrite(items);
        };
    }
    document.addEventListener('paste', function(e) {
        if (e.__yabSynthetic) return;
        const items = e.clipboardData && e.clipboardData.items ? Array.from(e.clipboardData.items) : [];
        const hasFile = items.some(i => i.kind === 'file') || (e.clipboardData && e.clipboardData.files && e.clipboardData.files.length > 0);
        if (hasFile) return;
        const hasText = e.clipboardData && e.clipboardData.getData('text/plain');
        const hasString = items.some(i => i.kind === 'string') || (e.clipboardData && e.clipboardData.types && Array.from(e.clipboardData.types).some(t => t.startsWith('text/')));
        if (hasText || hasString) return;
        if (!window.webkit || !window.webkit.messageHandlers || !window.webkit.messageHandlers.vectorClipboard) return;

        const target = document.activeElement || document.body;
        window.__yabOnPastedImage = function(b64) {
            if (!b64) return;
            try {
                const bin = atob(b64);
                const bytes = new Uint8Array(bin.length);
                for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
                const file = new File([bytes], 'pasted_image.png', { type: 'image/png' });
                const dt = new DataTransfer();
                dt.items.add(file);
                const evt = new ClipboardEvent('paste', {
                    bubbles: true,
                    cancelable: true,
                    clipboardData: dt
                });
                evt.__yabSynthetic = true;
                target.dispatchEvent(evt);
            } catch (err) {
                console.error('[YAB Clipboard Bridge] Failed to dispatch pasted image:', err);
            }
        };

        e.preventDefault();
        e.stopImmediatePropagation();
        window.webkit.messageHandlers.vectorClipboard.postMessage(JSON.stringify({
            action: 'pasteImage'
        }));
    }, true);
})();

(function() {
    function handleBlobDownload(a) {
        if (!a || !a.hasAttribute('download')) return false;
        const href = a.href || a.getAttribute('href') || '';
        if (!href || href.startsWith('javascript:')) return false;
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
            } else if action == "pasteImage" {
                if let Some(ref wv) = wv_opt {
                    let clipboard = gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD);
                    if let Some(pixbuf) = clipboard.wait_for_image() {
                        if let Ok(bytes) = pixbuf.save_to_bufferv("png", &[]) {
                            let b64 = glib::base64_encode(&bytes);
                            let js = format!(
                                "window.__yabOnPastedImage && window.__yabOnPastedImage('{}');",
                                b64
                            );
                            wv.evaluate_javascript(&js, None, None, gtk::gio::Cancellable::NONE, |_| {});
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

/// Injects standard rich-text formatting shortcuts (Ctrl+B, Ctrl+I, Ctrl+U)
/// for `contenteditable` elements, which WebKitGTK on Linux does not bind natively.
#[cfg(target_os = "linux")]
pub fn setup_editor_shortcuts(ucm: &webkit2gtk::UserContentManager) {
    use webkit2gtk::{UserContentInjectedFrames, UserContentManagerExt, UserScript, UserScriptInjectionTime};

    const EDITOR_SHORTCUTS_JS: &str = r#"(function() {
        if (window.__yabEditorShortcutsInit) return;
        window.__yabEditorShortcutsInit = true;

        var COMMANDS = {
            KeyB: 'bold',
            KeyI: 'italic',
            KeyU: 'underline'
        };

        document.addEventListener('keydown', function(e) {
            if (e.defaultPrevented) return;
            if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey) return;

            var cmd = COMMANDS[e.code];
            if (!cmd) return;

            var active = document.activeElement;
            if (!active) return;

            var isEditable = active.isContentEditable ||
                (active.closest && active.closest('[contenteditable="true"], [contenteditable=""]'));
            if (!isEditable) return;

            e.preventDefault();
            try {
                document.execCommand(cmd, false);
            } catch (_) {}
        });
    })();"#;

    let script = UserScript::new(
        EDITOR_SHORTCUTS_JS,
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