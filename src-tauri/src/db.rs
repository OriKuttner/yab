use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

static DB_CONN: OnceLock<Mutex<Connection>> = OnceLock::new();

/// Returns the persistent application data directory, creating it if needed.
pub fn data_dir() -> PathBuf {
    let base = std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(".local/share/yab");
    let _ = std::fs::create_dir_all(&base);
    base
}

fn init_db() -> Result<Connection, String> {
    let db_path = data_dir().join("browser.db");
    let conn = Connection::open(db_path).map_err(|e| format!("Failed to open browser.db: {}", e))?;

    conn.execute_batch(
        r#"
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;

        CREATE TABLE IF NOT EXISTS history (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            url TEXT NOT NULL UNIQUE,
            host TEXT NOT NULL,
            title TEXT NOT NULL DEFAULT '',
            favicon TEXT NOT NULL DEFAULT '',
            visit_count INTEGER NOT NULL DEFAULT 1,
            typed_count INTEGER NOT NULL DEFAULT 0,
            last_visit_at INTEGER NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_history_host ON history(host);
        CREATE INDEX IF NOT EXISTS idx_history_last_visit ON history(last_visit_at DESC);

        CREATE TABLE IF NOT EXISTS credentials_meta (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            origin TEXT NOT NULL,
            username TEXT NOT NULL,
            backend TEXT NOT NULL DEFAULT 'os_keyring',
            encrypted_password BLOB,
            nonce BLOB,
            updated_at INTEGER NOT NULL,
            UNIQUE(origin, username)
        );

        CREATE INDEX IF NOT EXISTS idx_credentials_origin ON credentials_meta(origin);

        CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS session_tabs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            tab_id TEXT NOT NULL,
            url TEXT NOT NULL,
            title TEXT NOT NULL DEFAULT '',
            favicon TEXT NOT NULL DEFAULT '',
            is_active INTEGER NOT NULL DEFAULT 0,
            position INTEGER NOT NULL DEFAULT 0
        );

        CREATE TABLE IF NOT EXISTS bookmark_folders (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL UNIQUE,
            position INTEGER NOT NULL DEFAULT 0,
            created_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS bookmarks (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            folder_id INTEGER REFERENCES bookmark_folders(id) ON DELETE CASCADE,
            title TEXT NOT NULL,
            url TEXT NOT NULL UNIQUE,
            favicon TEXT NOT NULL DEFAULT '',
            position INTEGER NOT NULL DEFAULT 0,
            created_at INTEGER NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_bookmarks_folder ON bookmarks(folder_id);

        INSERT OR IGNORE INTO bookmark_folders (name, position, created_at)
        VALUES ('general', 0, strftime('%s', 'now'));

        CREATE TABLE IF NOT EXISTS site_permissions (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            origin TEXT NOT NULL,
            permission_type TEXT NOT NULL,
            decision TEXT NOT NULL,
            updated_at INTEGER NOT NULL,
            UNIQUE(origin, permission_type)
        );
        "#,
    )
    .map_err(|e| format!("Failed to initialize database schema: {}", e))?;

    let _ = conn.execute(
        "ALTER TABLE session_tabs ADD COLUMN profile TEXT NOT NULL DEFAULT 'default'",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE session_tabs ADD COLUMN zoom_percent REAL NOT NULL DEFAULT 100.0",
        [],
    );

    Ok(conn)
}

/// Runs a closure with exclusive access to the shared SQLite connection.
pub fn with_db<F, R>(f: F) -> Result<R, String>
where
    F: FnOnce(&Connection) -> Result<R, String>,
{
    let mutex = DB_CONN.get_or_init(|| {
        let conn = init_db().expect("Failed to initialize SQLite browser database");
        Mutex::new(conn)
    });

    let guard = mutex
        .lock()
        .map_err(|_| "Failed to acquire database lock".to_string())?;
    f(&guard)
}

pub fn get_setting(key: &str) -> Option<String> {
    with_db(|conn| {
        let mut stmt = conn
            .prepare("SELECT value FROM settings WHERE key = ?1")
            .map_err(|e| e.to_string())?;
        let mut rows = stmt
            .query([key])
            .map_err(|e| e.to_string())?;
        if let Some(row) = rows.next().map_err(|e| e.to_string())? {
            let val: String = row.get(0).map_err(|e| e.to_string())?;
            Ok(Some(val))
        } else {
            Ok(None)
        }
    })
    .unwrap_or(None)
}

pub fn set_setting(key: &str, value: &str) -> Result<(), String> {
    with_db(|conn| {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [key, value],
        )
        .map_err(|e| format!("Failed to save setting {}: {}", key, e))?;
        Ok(())
    })
}
