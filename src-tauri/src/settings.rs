use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::db::with_db;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BrowserSettings {
    pub ask_download_location: bool,
    pub default_download_dir: String,
    pub omnibox_autocomplete: bool,
    pub search_engine: String,
    pub custom_search_url: String,
    pub restore_session: bool,
    pub auto_hide_delay_ms: u64,
    pub default_zoom: f64,
    pub password_manager_enabled: bool,
    pub tab_freeze_minutes: u64,
    pub disable_cors: bool,
    pub profiles: Vec<String>,
}

impl Default for BrowserSettings {
    fn default() -> Self {
        Self {
            ask_download_location: true,
            default_download_dir: String::new(),
            omnibox_autocomplete: true,
            search_engine: "duckduckgo".to_string(),
            custom_search_url: String::new(),
            restore_session: true,
            auto_hide_delay_ms: 5000,
            default_zoom: 1.0,
            password_manager_enabled: true,
            tab_freeze_minutes: 30,
            disable_cors: false,
            profiles: vec![
                "default".to_string(),
                "work".to_string(),
                "personal".to_string(),
            ],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionTab {
    pub tab_id: String,
    pub url: String,
    pub title: String,
    pub favicon: String,
    pub is_active: bool,
    pub profile: Option<String>,
    pub zoom_percent: Option<f64>,
}

#[tauri::command]
pub fn get_settings() -> Result<BrowserSettings, String> {
    with_db(|conn| {
        let mut stmt = conn
            .prepare("SELECT value FROM settings WHERE key = 'browser_settings'")
            .map_err(|e| e.to_string())?;

        let mut rows = stmt.query([]).map_err(|e| e.to_string())?;
        if let Some(row) = rows.next().map_err(|e| e.to_string())? {
            let json: String = row.get(0).map_err(|e| e.to_string())?;
            let parsed: BrowserSettings =
                serde_json::from_str(&json).unwrap_or_else(|_| BrowserSettings::default());
            Ok(parsed)
        } else {
            Ok(BrowserSettings::default())
        }
    })
}

#[tauri::command]
pub fn save_settings(app: tauri::AppHandle, settings: BrowserSettings) -> Result<(), String> {
    let json = serde_json::to_string(&settings).map_err(|e| e.to_string())?;
    with_db(|conn| {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('browser_settings', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![json],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })?;

    #[cfg(target_os = "linux")]
    {
        use tauri::Manager;
        let disable_cors = settings.disable_cors;
        for (label, webview) in app.webviews() {
            if label == "main" || label == "overlay" {
                continue;
            }
            let _ = webview.with_webview(move |platform_wv| {
                use webkit2gtk::{SettingsExt, WebViewExt};
                let wv = platform_wv.inner();
                if let Some(wk_settings) = WebViewExt::settings(&wv) {
                    wk_settings.set_disable_web_security(disable_cors);
                }
            });
        }
    }

    Ok(())
}

#[tauri::command]
pub fn save_session(tabs: Vec<SessionTab>) -> Result<(), String> {
    with_db(|conn| {
        conn.execute("DELETE FROM session_tabs", [])
            .map_err(|e| e.to_string())?;

        let mut stmt = conn
            .prepare(
                "INSERT INTO session_tabs (tab_id, url, title, favicon, is_active, position, profile, zoom_percent)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )
            .map_err(|e| e.to_string())?;

        for (idx, tab) in tabs.iter().enumerate() {
            let prof = tab.profile.as_deref().unwrap_or("default");
            let zoom = tab.zoom_percent.unwrap_or(100.0);
            stmt.execute(params![
                tab.tab_id,
                tab.url,
                tab.title,
                tab.favicon,
                if tab.is_active { 1 } else { 0 },
                idx as i64,
                prof,
                zoom,
            ])
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    })
}

#[tauri::command]
pub fn load_session() -> Result<Vec<SessionTab>, String> {
    with_db(|conn| {
        let mut stmt = conn
            .prepare(
                "SELECT tab_id, url, title, favicon, is_active, profile, zoom_percent
                 FROM session_tabs
                 ORDER BY position ASC",
            )
            .map_err(|e| e.to_string())?;

        let rows = stmt
            .query_map([], |row| {
                let is_active_int: i64 = row.get(4)?;
                Ok(SessionTab {
                    tab_id: row.get(0)?,
                    url: row.get(1)?,
                    title: row.get(2)?,
                    favicon: row.get(3)?,
                    is_active: is_active_int != 0,
                    profile: row.get(5).ok(),
                    zoom_percent: row.get(6).ok(),
                })
            })
            .map_err(|e| e.to_string())?;

        let mut result = Vec::new();
        for row in rows {
            result.push(row.map_err(|e| e.to_string())?);
        }
        Ok(result)
    })
}

#[tauri::command]
pub fn open_settings_window(app: tauri::AppHandle) -> Result<(), String> {
    use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};
    if let Some(win) = app.get_webview_window("settings") {
        let _ = win.show();
        let _ = win.set_focus();
        return Ok(());
    }

    WebviewWindowBuilder::new(
        &app,
        "settings",
        WebviewUrl::App("index.html?window=settings".into()),
    )
    .title("Settings")
    .inner_size(640.0, 700.0)
    .center()
    .decorations(false)
    .transparent(true)
    .always_on_top(true)
    .resizable(true)
    .build()
    .map_err(|e| e.to_string())?;

    Ok(())
}

#[tauri::command]
pub fn close_settings_window(app: tauri::AppHandle) -> Result<(), String> {
    use tauri::Manager;
    if let Some(win) = app.get_webview_window("settings") {
        win.close().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn open_modal_window(
    app: tauri::AppHandle,
    window_type: String,
    title: String,
    width: f64,
    height: f64,
) -> Result<(), String> {
    use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};
    let label = format!("modal-{}", window_type);
    if let Some(win) = app.get_webview_window(&label) {
        let _ = win.show();
        let _ = win.set_focus();
        return Ok(());
    }

    let url = format!("index.html?window={}", window_type);
    WebviewWindowBuilder::new(&app, &label, WebviewUrl::App(url.into()))
        .title(&title)
        .inner_size(width, height)
        .center()
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .resizable(true)
        .build()
        .map_err(|e| e.to_string())?;

    Ok(())
}

#[tauri::command]
pub fn show_modal_window(window: tauri::WebviewWindow) -> Result<(), String> {
    window.show().map_err(|e| e.to_string())?;
    let _ = window.set_focus();
    Ok(())
}

#[tauri::command]
pub fn close_modal_window(app: tauri::AppHandle, window_type: String) -> Result<(), String> {
    use tauri::Manager;
    let label = format!("modal-{}", window_type);
    if let Some(win) = app.get_webview_window(&label) {
        win.close().map_err(|e| e.to_string())?;
    }
    Ok(())
}
