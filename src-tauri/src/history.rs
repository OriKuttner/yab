use crate::db::{self, with_db};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use url::Url;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct UrlSuggestion {
    pub url: String,
    pub title: String,
    pub host: String,
    pub favicon: String,
    pub source: String, // "history" | "search"
}

fn now_epoch_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn should_record_url(raw_url: &str) -> bool {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return false;
    }
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        return false;
    }
    // Avoid cluttering history with search result redirect pages if desired? Keep normal pages and searches.
    true
}

/// Records a page visit in SQLite history.
/// `was_typed` gives higher Frecency weight when the user manually typed the URL.
pub fn record_visit(raw_url: &str, was_typed: bool) {
    if !should_record_url(raw_url) {
        return;
    }
    let parsed = match Url::parse(raw_url) {
        Ok(u) => u,
        Err(_) => return,
    };
    let host = parsed.host_str().unwrap_or("").to_lowercase();
    if host.is_empty() {
        return;
    }
    let normalized_url = parsed.to_string();
    let now = now_epoch_secs();
    let typed_inc: i64 = if was_typed { 1 } else { 0 };

    let _ = db::with_db(|conn| {
        conn.execute(
            r#"
            INSERT INTO history (url, host, title, visit_count, typed_count, last_visit_at)
            VALUES (?1, ?2, ?3, 1, ?4, ?5)
            ON CONFLICT(url) DO UPDATE SET
                visit_count = visit_count + 1,
                typed_count = typed_count + ?4,
                last_visit_at = ?5
            "#,
            params![normalized_url, host, host, typed_inc, now],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    });
}

/// Updates the stored page title for a visited URL.
pub fn update_history_title(raw_url: &str, title: &str) {
    let clean_title = title.trim();
    if clean_title.is_empty() || !should_record_url(raw_url) {
        return;
    }
    let normalized = Url::parse(raw_url)
        .map(|u| u.to_string())
        .unwrap_or_else(|_| raw_url.to_string());

    let _ = db::with_db(|conn| {
        conn.execute(
            "UPDATE history SET title = ?1 WHERE url = ?2",
            params![clean_title, normalized],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    });
}

/// Updates the stored favicon data URL for a visited URL (and its host entries without favicons).
pub fn update_history_favicon(raw_url: &str, favicon: &str) {
    if favicon.trim().is_empty() || !should_record_url(raw_url) {
        return;
    }
    let parsed = match Url::parse(raw_url) {
        Ok(u) => u,
        Err(_) => return,
    };
    let normalized = parsed.to_string();
    let host = parsed.host_str().unwrap_or("").to_lowercase();

    let _ = db::with_db(|conn| {
        conn.execute(
            "UPDATE history SET favicon = ?1 WHERE url = ?2",
            params![favicon, normalized],
        )
        .map_err(|e| e.to_string())?;
        if !host.is_empty() {
            let _ = conn.execute(
                "UPDATE history SET favicon = ?1 WHERE host = ?2 AND favicon = ''",
                params![favicon, host],
            );
        }
        Ok(())
    });
}

/// Clears all stored browsing history entries.
pub fn clear_history() {
    let _ = db::with_db(|conn| {
        conn.execute("DELETE FROM history", [])
            .map_err(|e| e.to_string())?;
        Ok(())
    });
}

fn query_local_history(query: &str, limit: usize) -> Vec<UrlSuggestion> {
    let q = query.trim().to_lowercase();
    let now = now_epoch_secs();

    let result = db::with_db(|conn| {
        if q.is_empty() {
            let mut stmt = conn
                .prepare(
                    r#"
                    SELECT url, title, host, favicon
                    FROM history
                    ORDER BY last_visit_at DESC
                    LIMIT ?1
                    "#,
                )
                .map_err(|e| e.to_string())?;

            let rows = stmt
                .query_map(params![limit as i64], |row| {
                    Ok(UrlSuggestion {
                        url: row.get(0)?,
                        title: row.get(1)?,
                        host: row.get(2)?,
                        favicon: row.get(3)?,
                        source: "history".to_string(),
                    })
                })
                .map_err(|e| e.to_string())?;

            return Ok(rows.filter_map(Result::ok).collect::<Vec<_>>());
        }

        let like_pattern = format!("%{}%", q);
        let prefix_pattern = format!("{}%", q);
        let www_prefix_pattern = format!("www.{}%", q);

        // Frecency ranking: prioritize direct host prefix matches, typed URLs, frequency, and recency
        let mut stmt = conn
            .prepare(
                r#"
                SELECT url, title, host, favicon, visit_count, typed_count, last_visit_at
                FROM history
                WHERE lower(url) LIKE ?1
                   OR lower(host) LIKE ?1
                   OR lower(title) LIKE ?1
                ORDER BY
                    (CASE
                        WHEN lower(host) LIKE ?2 OR lower(host) LIKE ?3 THEN 1000.0
                        WHEN lower(url) LIKE ?2 THEN 500.0
                        ELSE 0.0
                    END)
                    + (typed_count * 15.0 + visit_count * 3.0)
                    / (1.0 + MAX(0.0, (?4 - last_visit_at) / 86400.0) * 0.25) DESC
                LIMIT ?5
                "#,
            )
            .map_err(|e| e.to_string())?;

        let rows = stmt
            .query_map(
                params![like_pattern, prefix_pattern, www_prefix_pattern, now, limit as i64],
                |row| {
                    Ok(UrlSuggestion {
                        url: row.get(0)?,
                        title: row.get(1)?,
                        host: row.get(2)?,
                        favicon: row.get(3)?,
                        source: "history".to_string(),
                    })
                },
            )
            .map_err(|e| e.to_string())?;

        Ok(rows.filter_map(Result::ok).collect::<Vec<_>>())
    });

    result.unwrap_or_default()
}

fn percent_encode(input: &str) -> String {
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

async fn fetch_duckduckgo_suggestions(query: &str, limit: usize) -> Vec<UrlSuggestion> {
    let trimmed = query.trim();
    if trimmed.len() < 2
        || trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("localhost")
    {
        return Vec::new();
    }

    let endpoint = format!(
        "https://duckduckgo.com/ac/?q={}&type=list",
        percent_encode(trimmed)
    );

    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(2))
        .user_agent("VectorBrowser/0.1.0")
        .build()
    {
        Ok(c) => c,
        Err(_) => return Vec::new(),
    };

    let resp = match client.get(&endpoint).send().await {
        Ok(r) if r.status().is_success() => r,
        _ => return Vec::new(),
    };

    // DuckDuckGo type=list response format: ["query", ["suggestion 1", "suggestion 2", ...]]
    let json: serde_json::Value = match resp.json().await {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };

    let mut suggestions = Vec::new();
    if let Some(arr) = json.get(1).and_then(|v| v.as_array()) {
        for item in arr.iter().take(limit) {
            if let Some(phrase) = item.as_str() {
                let clean = phrase.trim();
                if !clean.is_empty() {
                    suggestions.push(UrlSuggestion {
                        url: format!("https://duckduckgo.com/?q={}", percent_encode(clean)),
                        title: clean.to_string(),
                        host: "DuckDuckGo Search".to_string(),
                        favicon: String::new(),
                        source: "search".to_string(),
                    });
                }
            }
        }
    }

    suggestions
}

/// Returns URL autocomplete suggestions:
/// 1. First searches local SQLite browsing history (Frecency-ranked).
/// 2. ONLY if no matching entries are found in local history, falls back to DuckDuckGo suggestions.
#[tauri::command]
pub async fn get_url_suggestions(query: String) -> Result<Vec<UrlSuggestion>, String> {
    let trimmed = query.trim().to_string();
    if trimmed.is_empty() {
        return Ok(query_local_history("", 6));
    }

    let history_matches = query_local_history(&trimmed, 7);
    if !history_matches.is_empty() {
        return Ok(history_matches);
    }

    // Only query DuckDuckGo when nothing similar exists in local browsing history
    let ddg_matches = fetch_duckduckgo_suggestions(&trimmed, 6).await;
    Ok(ddg_matches)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: i64,
    pub url: String,
    pub host: String,
    pub title: String,
    pub favicon: String,
    pub visit_count: i64,
    pub last_visit_at: i64,
}

#[tauri::command]
pub fn get_history(query: String, limit: i64) -> Result<Vec<HistoryEntry>, String> {
    let q = query.trim().to_lowercase();
    let lim = if limit <= 0 { 200 } else { limit };
    with_db(|conn| {
        let mut results = Vec::new();
        if q.is_empty() {
            let mut stmt = conn
                .prepare(
                    "SELECT id, url, host, title, favicon, visit_count, last_visit_at
                     FROM history
                     ORDER BY last_visit_at DESC
                     LIMIT ?1",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![lim], |row| {
                    Ok(HistoryEntry {
                        id: row.get(0)?,
                        url: row.get(1)?,
                        host: row.get(2)?,
                        title: row.get(3)?,
                        favicon: row.get(4)?,
                        visit_count: row.get(5)?,
                        last_visit_at: row.get(6)?,
                    })
                })
                .map_err(|e| e.to_string())?;
            for row in rows {
                results.push(row.map_err(|e| e.to_string())?);
            }
        } else {
            let pattern = format!("%{}%", q);
            let mut stmt = conn
                .prepare(
                    "SELECT id, url, host, title, favicon, visit_count, last_visit_at
                     FROM history
                     WHERE LOWER(title) LIKE ?1 OR LOWER(url) LIKE ?1 OR LOWER(host) LIKE ?1
                     ORDER BY last_visit_at DESC
                     LIMIT ?2",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![pattern, lim], |row| {
                    Ok(HistoryEntry {
                        id: row.get(0)?,
                        url: row.get(1)?,
                        host: row.get(2)?,
                        title: row.get(3)?,
                        favicon: row.get(4)?,
                        visit_count: row.get(5)?,
                        last_visit_at: row.get(6)?,
                    })
                })
                .map_err(|e| e.to_string())?;
            for row in rows {
                results.push(row.map_err(|e| e.to_string())?);
            }
        }
        Ok(results)
    })
}

#[tauri::command]
pub fn delete_history_entry(id: i64) -> Result<(), String> {
    with_db(|conn| {
        conn.execute("DELETE FROM history WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    })
}

#[tauri::command]
pub fn clear_all_history() -> Result<(), String> {
    clear_history();
    Ok(())
}

