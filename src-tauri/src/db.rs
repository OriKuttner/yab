use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

static DB_CONN: OnceLock<Mutex<Connection>> = OnceLock::new();

/// Returns the persistent application data directory, creating it if needed.
pub fn data_dir() -> PathBuf {
    let base = std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(".local/share/com.ori.tauri-app");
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
        "#,
    )
    .map_err(|e| format!("Failed to initialize database schema: {}", e))?;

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
