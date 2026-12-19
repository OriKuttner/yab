use tauri::{Emitter, Manager};

pub mod adblock;
pub mod bookmarks;
pub mod credentials;
pub mod db;
pub mod eval;
pub mod help_chat;
pub mod history;
pub mod mcp;
pub mod pwa;
pub mod settings;
pub mod tabs;

// Learn more about Tauri commands at https://tauri.app/develop/calling-rust/
#[tauri::command]
fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let cli_args: Vec<String> = std::env::args().collect();
    if cli_args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "yab - Yet Another Browser\n\n\
             Usage: yab [OPTIONS]\n\n\
             Options:\n  \
               --pwa <URL>          Open URL in PWA mode (skips main browser windows)\n  \
               --title <TITLE>      Set custom window title for PWA mode\n  \
               --dynamic-title      Allow page title changes when --title is set\n  \
               --profile <PROFILE>  Set profile name for PWA mode\n  \
               -h, --help           Show this help message and exit\n\n{}",
            mcp::MCP_HELP_TEXT
        );
        return;
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            // Check if invoked with --pwa
            let mut pwa_url = None;
            let mut custom_title = None;
            let mut dynamic_title = false;
            let mut profile = None;
            let mut i = 0;
            while i < argv.len() {
                let arg = &argv[i];
                if let Some(url) = arg.strip_prefix("--pwa=") {
                    pwa_url = Some(url.to_string());
                } else if arg == "--pwa" && i + 1 < argv.len() {
                    i += 1;
                    pwa_url = Some(argv[i].clone());
                } else if let Some(t) = arg.strip_prefix("--title=") {
                    custom_title = Some(t.to_string());
                } else if arg == "--title" && i + 1 < argv.len() {
                    i += 1;
                    custom_title = Some(argv[i].clone());
                } else if arg == "--dynamic-title" {
                    dynamic_title = true;
                } else if let Some(p) = arg.strip_prefix("--profile=") {
                    profile = Some(p.to_string());
                } else if arg == "--profile" && i + 1 < argv.len() {
                    i += 1;
                    profile = Some(argv[i].clone());
                }
                i += 1;
            }

            if let Some(url) = pwa_url {
                let _ = pwa::open_pwa_window(app, &url, custom_title.as_deref(), dynamic_title, profile.as_deref());
            } else {
                if let Some(main_window) = app.get_window("main") {
                    let _ = main_window.unminimize();
                    let _ = main_window.show();
                    let _ = main_window.set_focus();
                    if let Some(overlay) = app.get_webview_window("overlay") {
                        let _ = overlay.show();
                        let _ = overlay.set_focus();
                    }
                } else {
                    let _ = create_main_browser_windows(app);
                }
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            // Check if initial startup requested a PWA window
            let args: Vec<String> = std::env::args().collect();
            let mut startup_pwa = None;
            let mut startup_title = None;
            let mut startup_dynamic_title = false;
            let mut startup_profile = None;

            let mut i = 0;
            while i < args.len() {
                let arg = &args[i];
                if let Some(url) = arg.strip_prefix("--pwa=") {
                    startup_pwa = Some(url.to_string());
                } else if arg == "--pwa" && i + 1 < args.len() {
                    i += 1;
                    startup_pwa = Some(args[i].clone());
                } else if let Some(t) = arg.strip_prefix("--title=") {
                    startup_title = Some(t.to_string());
                } else if arg == "--title" && i + 1 < args.len() {
                    i += 1;
                    startup_title = Some(args[i].clone());
                } else if arg == "--dynamic-title" {
                    startup_dynamic_title = true;
                } else if let Some(p) = arg.strip_prefix("--profile=") {
                    startup_profile = Some(p.to_string());
                } else if arg == "--profile" && i + 1 < args.len() {
                    i += 1;
                    startup_profile = Some(args[i].clone());
                }
                i += 1;
            }

            init_exe_fingerprint();

            // If launched in PWA mode, ONLY open PWA window and skip main browser windows
            if let Some(url) = startup_pwa {
                let _ = pwa::open_pwa_window(
                    app.handle(),
                    &url,
                    startup_title.as_deref(),
                    startup_dynamic_title,
                    startup_profile.as_deref(),
                );
                let _ = pwa::restore_open_pwa_windows_after_restart(app.handle());
                // Start native MCP server on port 3567
                crate::mcp::start_mcp_server(app.handle().clone());
                return Ok(());
            }

            let restored_pwas = pwa::restore_open_pwa_windows_after_restart(app.handle());
            if !restored_pwas {
                create_main_browser_windows(app.handle())?;
            }

            // Start native MCP server on port 3567
            crate::mcp::start_mcp_server(app.handle().clone());

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            greet,
            tabs::open_tab,
            tabs::open_downloaded_file,
            tabs::show_in_folder,
            tabs::close_tab,
            tabs::switch_tab,
            tabs::navigate_tab,
            tabs::go_back,
            tabs::go_forward,
            tabs::find_in_page,
            tabs::find_next,
            tabs::find_previous,
            tabs::clear_find_in_page,
            tabs::print_tab,
            tabs::toggle_fullscreen_window,
            tabs::exit_fullscreen_window,
            tabs::reload_tab,
            tabs::zoom_tab,
            tabs::set_tab_zoom,
            tabs::clear_browsing_data,
            tabs::check_tls_certificate,
            tabs::allow_insecure_host,
            tabs::show_overlay,
            tabs::show_overlay_permission,
            tabs::set_overlay_height,
            tabs::hide_overlay,
            tabs::autofill_credential,
            history::get_url_suggestions,
            credentials::save_credential,
            credentials::get_credentials_for_origin,
            credentials::delete_credential,
            credentials::get_credentials_backend_status,
            settings::get_settings,
            settings::save_settings,
            settings::save_session,
            settings::load_session,
            bookmarks::get_bookmarks,
            bookmarks::add_bookmark,
            bookmarks::delete_bookmark,
            bookmarks::delete_bookmark_by_url,
            bookmarks::move_bookmark,
            bookmarks::create_bookmark_folder,
            bookmarks::rename_bookmark_folder,
            bookmarks::delete_bookmark_folder,
            history::get_history,
            history::delete_history_entry,
            history::clear_all_history,
            tabs::respond_permission_request,
            tabs::set_tab_muted,
            tabs::get_site_permissions,
            tabs::delete_site_permission,
            tabs::open_devtools,
            tabs::get_user_agent,
            tabs::set_user_agent,
            tabs::get_default_user_agent,
            eval::get_site_cookies,
            eval::delete_site_cookie,
            eval::clear_site_cookies,
            eval::get_site_storage_data,
            eval::eval_js_in_tab,
            pwa::install_pwa,
            pwa::list_installed_pwas,
            pwa::uninstall_pwa,
            pwa::clear_pwa_storage,
            help_chat::get_help_context,
            help_chat::get_yab_help_text,
            help_chat::get_default_system_prompt,
            help_chat::get_daphy_memory,
            help_chat::save_daphy_memory,
            help_chat::get_daphy_config,
            help_chat::save_daphy_config,
            help_chat::daphy_chat_completion,
            check_and_restart_if_updated_cmd
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

static INITIAL_EXE_FINGERPRINT: std::sync::OnceLock<(std::path::PathBuf, u64, Option<std::time::SystemTime>)> =
    std::sync::OnceLock::new();

fn init_exe_fingerprint() {
    if let Ok(exe) = std::env::current_exe() {
        if let Ok(meta) = std::fs::metadata(&exe) {
            let _ = INITIAL_EXE_FINGERPRINT.set((exe, meta.len(), meta.modified().ok()));
        }
    }
}

#[tauri::command]
fn check_and_restart_if_updated_cmd(app: tauri::AppHandle) {
    check_and_restart_if_updated(app);
}

pub fn check_and_restart_if_updated(app: tauri::AppHandle) {
    let mut updated = false;

    if let Ok(current) = std::env::current_exe() {
        if current.to_string_lossy().ends_with(" (deleted)") {
            updated = true;
        }
    }

    if !updated {
        if let Some((path, init_len, init_mtime)) = INITIAL_EXE_FINGERPRINT.get() {
            if let Ok(meta) = std::fs::metadata(path) {
                if meta.len() != *init_len || meta.modified().ok() != *init_mtime {
                    updated = true;
                }
            }
        }
    }

    if updated {
        pwa::save_open_pwa_windows_for_restart();
        app.restart();
    }
}

pub fn create_main_browser_windows(app: &tauri::AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    if app.get_window("main").is_some() {
        return Ok(());
    }

    #[cfg(target_os = "linux")]
    {
        gtk::Widget::set_default_direction(gtk::TextDirection::Ltr);
        use webkit2gtk::WebContextExt;
        if let Some(ctx) = webkit2gtk::WebContext::default() {
            ctx.set_favicon_database_directory(None);
            if let Some(mgr) = ctx.website_data_manager() {
                crate::tabs::configure_persistent_cookies(&mgr);
            }
        }
    }

    // Create main as a pure native OS host window (with standard titlebar & borders, no Angular webview)
    let main_window = tauri::window::WindowBuilder::new(app, "main")
        .title("Vector Browser")
        .inner_size(1280.0, 800.0)
        .decorations(true)
        .resizable(true)
        .visible(true)
        .build()?;

    // Create the single dedicated transparent Overlay window that renders the Angular UI
    let overlay_window = tauri::WebviewWindowBuilder::new(
        app,
        "overlay",
        tauri::WebviewUrl::App("index.html".into()),
    )
    .title("Vector Browser Overlay")
    .inner_size(1280.0, 800.0)
    .transparent(true)
    .decorations(false)
    .skip_taskbar(true)
    .shadow(false)
    .visible(false)
    .build()?;

    #[cfg(target_os = "linux")]
    {
        use gtk::prelude::*;
        use webkit2gtk::WebViewExt;

        let _ = overlay_window.with_webview(|platform_webview| {
            let wv = platform_webview.inner();
            wv.set_background_color(&gdk::RGBA::new(0.0, 0.0, 0.0, 0.0));
        });

        if let (Ok(main_gtk), Ok(overlay_gtk)) =
            (main_window.gtk_window(), overlay_window.gtk_window())
        {
            overlay_gtk.set_app_paintable(true);
            overlay_gtk.connect_draw(|_win, cr| {
                cr.set_operator(gdk::cairo::Operator::Source);
                cr.set_source_rgba(0.0, 0.0, 0.0, 0.0);
                let _ = cr.paint();
                glib::Propagation::Proceed
            });
            // Bind overlay as transient child of main: stays above main, yields to other desktop apps
            overlay_gtk.set_transient_for(Some(&main_gtk));

            // Hide/restore overlay cleanly when main is minimized/unminimized
            let app_for_state = app.clone();
            main_gtk.connect_window_state_event(move |_win, event| {
                let is_iconified = event
                    .new_window_state()
                    .contains(gdk::WindowState::ICONIFIED);
                if let Some(overlay) = app_for_state.get_webview_window("overlay") {
                    if is_iconified {
                        let _ = overlay.hide();
                    } else if crate::tabs::OVERLAY_MODE
                        .load(std::sync::atomic::Ordering::SeqCst)
                        != crate::tabs::OVERLAY_MODE_HIDDEN
                    {
                        crate::tabs::sync_overlay_geometry(&app_for_state);
                        let _ = overlay.show();
                    }
                }
                glib::Propagation::Proceed
            });

            // Intercept browser shortcuts at the top-level main window before child WebViews
            let app_for_keys = app.clone();
            main_gtk.connect_key_press_event(move |_win, event| {
                crate::tabs::handle_gtk_key_press(&app_for_keys, event)
            });
        }

        // Wait briefly for the X11 WM to decorate & position main, then snap overlay inside client area
        let app_for_init = app.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(80), move || {
            crate::tabs::sync_overlay_geometry(&app_for_init);
            if let Some(overlay) = app_for_init.get_webview_window("overlay") {
                let _ = overlay.show();
                let _ = overlay.set_focus();
            }
        });
    }

    #[cfg(not(target_os = "linux"))]
    {
        crate::tabs::sync_overlay_geometry(app);
        let _ = overlay_window.show();
        let _ = overlay_window.set_focus();
    }

    let app_handle = app.clone();
    main_window.on_window_event(move |event| match event {
        tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) => {
            crate::tabs::sync_overlay_geometry(&app_handle);
        }
        tauri::WindowEvent::CloseRequested { .. } => {
            if let Some(overlay) = app_handle.get_webview_window("overlay") {
                let _ = overlay.close();
            }
        }
        _ => {}
    });

    let app_handle_overlay = app.clone();
    overlay_window.on_window_event(move |event| match event {
        tauri::WindowEvent::CloseRequested { .. } => {
            if let Some(main) = app_handle_overlay.get_window("main") {
                let _ = main.close();
            }
        }
        tauri::WindowEvent::Focused(false) => {
            if crate::tabs::OVERLAY_MODE.load(std::sync::atomic::Ordering::SeqCst)
                == crate::tabs::OVERLAY_MODE_URL_BAR
            {
                if let Some(overlay) = app_handle_overlay.get_webview_window("overlay") {
                    let _ = overlay.emit("overlay-unfocused", ());
                }
            }
        }
        _ => {}
    });

    Ok(())
}

/// Runs the lightweight MCP stdio proxy without initializing Tauri or WebKitGTK.
pub fn run_mcp_stdio() {
    let rt = tokio::runtime::Runtime::new().expect("Failed to create tokio runtime");
    rt.block_on(mcp::run_stdio_loop());
}