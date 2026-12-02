use tauri::{AppHandle, Manager};
use serde::{Deserialize, Serialize};
use rusqlite::Connection;
use std::path::PathBuf;
use std::fs;

#[derive(Debug, Serialize, Deserialize)]
pub struct CookieInfo {
    pub name: String,
    pub value: String,
    pub host: String,
    pub path: String,
    pub expiry: Option<i64>,
    pub is_secure: bool,
    pub is_http_only: bool,
    pub same_site: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StorageItem {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SiteStorageData {
    pub local_storage: Vec<StorageItem>,
    pub session_storage: Vec<StorageItem>,
    pub indexed_db_names: Vec<String>,
}

fn decode_utf16le_or_utf8(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    // WebKitGTK stores LocalStorage strings as UTF-16LE blobs
    if bytes.len() % 2 == 0 {
        let u16_vec: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
            .collect();
        let decoded = String::from_utf16_lossy(&u16_vec);
        if !decoded.is_empty() {
            return decoded;
        }
    }
    String::from_utf8_lossy(bytes).to_string()
}

fn find_profile_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(home_str) = std::env::var("HOME") {
        let base = PathBuf::from(home_str).join(".local/share/yab");
        dirs.push(base.clone());
        let profiles_dir = base.join("profiles");
        if let Ok(entries) = fs::read_dir(&profiles_dir) {
            for entry in entries.flatten() {
                if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    dirs.push(entry.path());
                }
            }
        }
    }
    dirs
}

fn get_cookies_db_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for base in find_profile_dirs() {
        let p = base.join("cookies.sqlite");
        if p.exists() {
            paths.push(p);
        }
    }
    paths
}

#[tauri::command]
pub async fn get_site_cookies(domain: String) -> Result<Vec<CookieInfo>, String> {
    let mut cookies = Vec::new();
    let db_paths = get_cookies_db_paths();
    let clean_domain = domain.trim_start_matches("www.").to_lowercase();

    for db_path in db_paths {
        if let Ok(conn) = Connection::open_with_flags(&db_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY) {
            let mut stmt = conn
                .prepare(
                    "SELECT name, value, host, path, expiry, isSecure, isHttpOnly, sameSite
                     FROM moz_cookies
                     WHERE host LIKE ?1 OR host LIKE ?2",
                )
                .map_err(|e| e.to_string())?;

            let domain_pattern = format!("%{}%", clean_domain);
            let dot_domain_pattern = format!("%.{}%", clean_domain);

            let rows = stmt
                .query_map([&domain_pattern, &dot_domain_pattern], |row| {
                    let same_site_raw: Option<i32> = row.get(7).unwrap_or(None);
                    let same_site = match same_site_raw {
                        Some(1) => Some("Lax".to_string()),
                        Some(2) => Some("Strict".to_string()),
                        _ => None,
                    };

                    Ok(CookieInfo {
                        name: row.get(0).unwrap_or_default(),
                        value: row.get(1).unwrap_or_default(),
                        host: row.get(2).unwrap_or_default(),
                        path: row.get(3).unwrap_or_default(),
                        expiry: row.get(4).unwrap_or(None),
                        is_secure: row.get::<_, i32>(5).unwrap_or(0) != 0,
                        is_http_only: row.get::<_, i32>(6).unwrap_or(0) != 0,
                        same_site,
                    })
                })
                .map_err(|e| e.to_string())?;

            for cookie in rows.flatten() {
                if !cookies.iter().any(|c: &CookieInfo| c.name == cookie.name && c.host == cookie.host) {
                    cookies.push(cookie);
                }
            }
        }
    }

    Ok(cookies)
}

#[tauri::command]
pub async fn delete_site_cookie(name: String, host: String) -> Result<(), String> {
    for db_path in get_cookies_db_paths() {
        if let Ok(conn) = Connection::open(&db_path) {
            let _ = conn.execute(
                "DELETE FROM moz_cookies WHERE name = ?1 AND host = ?2",
                [&name, &host],
            );
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn clear_site_cookies(domain: String) -> Result<(), String> {
    let clean_domain = domain.trim_start_matches("www.").to_lowercase();
    let domain_pattern = format!("%{}%", clean_domain);
    let dot_domain_pattern = format!("%.{}%", clean_domain);

    for db_path in get_cookies_db_paths() {
        if let Ok(conn) = Connection::open(&db_path) {
            let _ = conn.execute(
                "DELETE FROM moz_cookies WHERE host LIKE ?1 OR host LIKE ?2",
                [&domain_pattern, &dot_domain_pattern],
            );
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn get_site_storage_data(
    app: AppHandle,
    tab_id: Option<String>,
    domain: String,
) -> Result<SiteStorageData, String> {
    let mut local_storage = Vec::new();
    let session_storage = Vec::new();
    let mut indexed_db_names = Vec::new();

    let clean_domain = domain.trim_start_matches("www.").to_lowercase();

    // 1. Read LocalStorage directly from SQLite files across all profile paths
    for base in find_profile_dirs() {
        let ls_dir = base.join("localstorage");
        if ls_dir.exists() {
            if let Ok(entries) = fs::read_dir(&ls_dir) {
                for entry in entries.flatten() {
                    let fname = entry.file_name().to_string_lossy().to_string();
                    if fname.contains(&clean_domain) && fname.ends_with(".localstorage") {
                        if let Ok(conn) = Connection::open_with_flags(&entry.path(), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY) {
                            if let Ok(mut stmt) = conn.prepare("SELECT key, value FROM ItemTable") {
                                if let Ok(rows) = stmt.query_map([], |row| {
                                    let key: String = row.get(0).unwrap_or_default();
                                    let val_blob: Vec<u8> = row.get(1).unwrap_or_default();
                                    let value = decode_utf16le_or_utf8(&val_blob);
                                    Ok(StorageItem { key, value })
                                }) {
                                    for item in rows.flatten() {
                                        if !local_storage.iter().any(|existing: &StorageItem| existing.key == item.key) {
                                            local_storage.push(item);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // 2. Scan IndexedDB directories for databases
        let idb_dir = base.join("databases/indexeddb/v1");
        if idb_dir.exists() {
            if let Ok(entries) = fs::read_dir(&idb_dir) {
                for entry in entries.flatten() {
                    let origin_name = entry.file_name().to_string_lossy().to_string();
                    if origin_name.contains(&clean_domain) {
                        let origin_path = entry.path();
                        if let Ok(sub_entries) = fs::read_dir(&origin_path) {
                            for sub in sub_entries.flatten() {
                                let idb_file = sub.path().join("IndexedDB.sqlite3");
                                if idb_file.exists() {
                                    if let Ok(conn) = Connection::open_with_flags(&idb_file, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY) {
                                        if let Ok(mut stmt) = conn.prepare("SELECT value FROM IDBDatabaseInfo WHERE key = 1 OR key LIKE '%name%' LIMIT 5") {
                                            if let Ok(rows) = stmt.query_map([], |row| -> rusqlite::Result<Option<String>> {
                                                let val: Result<String, _> = row.get(0);
                                                Ok(val.ok())
                                            }) {
                                                for name_opt in rows.flatten() {
                                                    if let Some(n) = name_opt {
                                                        if !n.is_empty() && !indexed_db_names.contains(&n) {
                                                            indexed_db_names.push(n);
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    if indexed_db_names.is_empty() {
                                        let default_name = format!("{}_db", clean_domain);
                                        if !indexed_db_names.contains(&default_name) {
                                            indexed_db_names.push(default_name);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 3. Fall back to JS evaluation in tab if available
    if let Some(tab_window_label) = tab_id {
        if let Some(webview) = app.get_webview_window(&tab_window_label) {
            let script = r#"
            (function() {
                try {
                    var ls = [];
                    for (var i = 0; i < localStorage.length; i++) {
                        var k = localStorage.key(i);
                        ls.push({ key: k, value: localStorage.getItem(k) || "" });
                    }
                    var ss = [];
                    for (var j = 0; j < sessionStorage.length; j++) {
                        var sk = sessionStorage.key(j);
                        ss.push({ key: sk, value: sessionStorage.getItem(sk) || "" });
                    }
                    return JSON.stringify({ local: ls, session: ss });
                } catch(e) {
                    return JSON.stringify({ error: e.toString() });
                }
            })()
            "#;
            let _ = webview.eval(script);
        }
    }

    Ok(SiteStorageData {
        local_storage,
        session_storage,
        indexed_db_names,
    })
}

#[tauri::command]
pub async fn eval_js_in_tab(app: AppHandle, tab_id: String, script: String) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(&tab_id) {
        window.eval(&script).map_err(|e| e.to_string())?;
        Ok(())
    } else {
        Err(format!("Tab window '{}' not found", tab_id))
    }
}