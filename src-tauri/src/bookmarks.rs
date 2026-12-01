use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::db::with_db;

fn now_ts() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BookmarkFolder {
    pub id: i64,
    pub name: String,
    pub position: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BookmarkItem {
    pub id: i64,
    pub folder_id: Option<i64>,
    pub title: String,
    pub url: String,
    pub favicon: String,
    pub position: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BookmarksData {
    pub folders: Vec<BookmarkFolder>,
    pub bookmarks: Vec<BookmarkItem>,
}

#[tauri::command]
pub fn get_bookmarks() -> Result<BookmarksData, String> {
    with_db(|conn| {
        let mut f_stmt = conn
            .prepare("SELECT id, name, position FROM bookmark_folders ORDER BY position ASC, id ASC")
            .map_err(|e| e.to_string())?;
        let f_rows = f_stmt
            .query_map([], |row| {
                Ok(BookmarkFolder {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    position: row.get(2)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut folders = Vec::new();
        for row in f_rows {
            folders.push(row.map_err(|e| e.to_string())?);
        }

        let mut b_stmt = conn
            .prepare(
                "SELECT id, folder_id, title, url, favicon, position
                 FROM bookmarks
                 ORDER BY position ASC, id DESC",
            )
            .map_err(|e| e.to_string())?;
        let b_rows = b_stmt
            .query_map([], |row| {
                Ok(BookmarkItem {
                    id: row.get(0)?,
                    folder_id: row.get(1)?,
                    title: row.get(2)?,
                    url: row.get(3)?,
                    favicon: row.get(4)?,
                    position: row.get(5)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut bookmarks = Vec::new();
        for row in b_rows {
            bookmarks.push(row.map_err(|e| e.to_string())?);
        }

        Ok(BookmarksData { folders, bookmarks })
    })
}

#[tauri::command]
pub fn add_bookmark(
    title: String,
    url: String,
    favicon: String,
    folder_id: Option<i64>,
) -> Result<BookmarkItem, String> {
    let ts = now_ts();
    let clean_title = if title.trim().is_empty() {
        url.clone()
    } else {
        title.trim().to_string()
    };
    with_db(|conn| {
        conn.execute(
            "INSERT INTO bookmarks (folder_id, title, url, favicon, position, created_at)
             VALUES (?1, ?2, ?3, ?4, 0, ?5)
             ON CONFLICT(url) DO UPDATE SET
               title = excluded.title,
               favicon = excluded.favicon,
               folder_id = COALESCE(excluded.folder_id, bookmarks.folder_id)",
            params![folder_id, clean_title, url, favicon, ts],
        )
        .map_err(|e| e.to_string())?;

        conn.query_row(
            "SELECT id, folder_id, title, url, favicon, position FROM bookmarks WHERE url = ?1",
            params![url],
            |row| {
                Ok(BookmarkItem {
                    id: row.get(0)?,
                    folder_id: row.get(1)?,
                    title: row.get(2)?,
                    url: row.get(3)?,
                    favicon: row.get(4)?,
                    position: row.get(5)?,
                })
            },
        )
        .map_err(|e| e.to_string())
    })
}

#[tauri::command]
pub fn delete_bookmark(id: i64) -> Result<(), String> {
    with_db(|conn| {
        conn.execute("DELETE FROM bookmarks WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    })
}

#[tauri::command]
pub fn delete_bookmark_by_url(url: String) -> Result<(), String> {
    with_db(|conn| {
        conn.execute("DELETE FROM bookmarks WHERE url = ?1", params![url])
            .map_err(|e| e.to_string())?;
        Ok(())
    })
}

#[tauri::command]
pub fn move_bookmark(id: i64, folder_id: Option<i64>) -> Result<(), String> {
    with_db(|conn| {
        conn.execute(
            "UPDATE bookmarks SET folder_id = ?1 WHERE id = ?2",
            params![folder_id, id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })
}

#[tauri::command]
pub fn create_bookmark_folder(name: String) -> Result<BookmarkFolder, String> {
    let clean = name.trim().to_string();
    if clean.is_empty() {
        return Err("Folder name cannot be empty".to_string());
    }
    let ts = now_ts();
    with_db(|conn| {
        conn.execute(
            "INSERT INTO bookmark_folders (name, position, created_at) VALUES (?1, 0, ?2)",
            params![clean, ts],
        )
        .map_err(|e| e.to_string())?;
        let id = conn.last_insert_rowid();
        Ok(BookmarkFolder {
            id,
            name: clean,
            position: 0,
        })
    })
}

#[tauri::command]
pub fn rename_bookmark_folder(id: i64, name: String) -> Result<(), String> {
    let clean = name.trim().to_string();
    if clean.is_empty() {
        return Err("Folder name cannot be empty".to_string());
    }
    with_db(|conn| {
        conn.execute(
            "UPDATE bookmark_folders SET name = ?1 WHERE id = ?2",
            params![clean, id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })
}

#[tauri::command]
pub fn delete_bookmark_folder(id: i64) -> Result<(), String> {
    with_db(|conn| {
        conn.execute("DELETE FROM bookmark_folders WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    })
}
