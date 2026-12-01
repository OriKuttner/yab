use crate::db;
use chacha20poly1305::{
    aead::{Aead, KeyInit},
    ChaCha20Poly1305, Nonce,
};
use rand::RngCore;
use rusqlite::params;
use serde::Serialize;
use std::time::{SystemTime, UNIX_EPOCH};
use url::Url;

const KEYRING_SERVICE: &str = "vector-browser";

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SavedCredential {
    pub origin: String,
    pub username: String,
    pub password: String,
    pub backend: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CredentialSummary {
    pub origin: String,
    pub username: String,
    pub backend: String,
}

/// Unified credentials backend trait per UI/UX architecture (OS Keyring + Encrypted Vault fallback).
pub trait CredentialsStore {
    fn save(&self, origin: &str, username: &str, password: &str) -> Result<String, String>;
    fn get_all_for_origin(&self, origin: &str) -> Result<Vec<SavedCredential>, String>;
    fn delete(&self, origin: &str, username: &str) -> Result<(), String>;
}

/// Extracts strict origin (`scheme://host[:port]`) from a URL for Exact Origin Match protection.
pub fn extract_origin(raw_url: &str) -> Option<String> {
    let parsed = Url::parse(raw_url).ok()?;
    let scheme = parsed.scheme();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let host = parsed.host_str()?.to_lowercase();
    match parsed.port() {
        Some(port) => Some(format!("{}://{}:{}", scheme, host, port)),
        None => Some(format!("{}://{}", scheme, host)),
    }
}

fn now_epoch_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn keyring_account_key(origin: &str, username: &str) -> String {
    format!("{}|{}", origin, username)
}

fn load_or_create_vault_key() -> Result<[u8; 32], String> {
    let key_path = db::data_dir().join(".vault.key");
    if key_path.exists() {
        let bytes = std::fs::read(&key_path).map_err(|e| format!("Failed to read vault key: {}", e))?;
        if bytes.len() == 32 {
            let mut key = [0u8; 32];
            key.copy_from_slice(&bytes);
            return Ok(key);
        }
    }

    let mut key = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut key);
    std::fs::write(&key_path, &key).map_err(|e| format!("Failed to write vault key: {}", e))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600));
    }

    Ok(key)
}

fn encrypt_password(plaintext: &str) -> Result<(Vec<u8>, Vec<u8>), String> {
    let key = load_or_create_vault_key()?;
    let cipher = ChaCha20Poly1305::new((&key).into());
    let mut nonce_bytes = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(nonce, plaintext.as_bytes())
        .map_err(|_| "Failed to encrypt credential".to_string())?;
    Ok((ciphertext, nonce_bytes.to_vec()))
}

fn decrypt_password(ciphertext: &[u8], nonce_bytes: &[u8]) -> Result<String, String> {
    if nonce_bytes.len() != 12 {
        return Err("Invalid encryption nonce".to_string());
    }
    let key = load_or_create_vault_key()?;
    let cipher = ChaCha20Poly1305::new((&key).into());
    let nonce = Nonce::from_slice(nonce_bytes);
    let plaintext = cipher
        .decrypt(nonce, ciphertext)
        .map_err(|_| "Failed to decrypt credential".to_string())?;
    String::from_utf8(plaintext).map_err(|_| "Invalid UTF-8 credential".to_string())
}

pub struct HybridCredentialsStore;

impl HybridCredentialsStore {
    pub fn new() -> Self {
        Self
    }

    fn try_keyring_save(origin: &str, username: &str, password: &str) -> Result<(), String> {
        let account = keyring_account_key(origin, username);
        let entry = keyring::Entry::new(KEYRING_SERVICE, &account).map_err(|e| e.to_string())?;
        entry.set_password(password).map_err(|e| e.to_string())
    }

    fn try_keyring_get(origin: &str, username: &str) -> Result<String, String> {
        let account = keyring_account_key(origin, username);
        let entry = keyring::Entry::new(KEYRING_SERVICE, &account).map_err(|e| e.to_string())?;
        entry.get_password().map_err(|e| e.to_string())
    }

    fn try_keyring_delete(origin: &str, username: &str) {
        let account = keyring_account_key(origin, username);
        if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, &account) {
            let _ = entry.delete_credential();
        }
    }

    pub fn has_exact_credential(&self, origin: &str, username: &str, password: &str) -> bool {
        if let Ok(list) = self.get_all_for_origin(origin) {
            return list
                .iter()
                .any(|c| c.username == username && c.password == password);
        }
        false
    }

    pub fn get_summaries_for_origin(&self, origin: &str) -> Result<Vec<CredentialSummary>, String> {
        let clean_origin = extract_origin(origin).unwrap_or_else(|| origin.to_lowercase());
        db::with_db(|conn| {
            let mut stmt = conn
                .prepare(
                    "SELECT origin, username, backend FROM credentials_meta WHERE origin = ?1 ORDER BY updated_at DESC",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![clean_origin], |row| {
                    Ok(CredentialSummary {
                        origin: row.get(0)?,
                        username: row.get(1)?,
                        backend: row.get(2)?,
                    })
                })
                .map_err(|e| e.to_string())?;
            Ok(rows.filter_map(Result::ok).collect())
        })
    }
}

impl CredentialsStore for HybridCredentialsStore {
    fn save(&self, origin: &str, username: &str, password: &str) -> Result<String, String> {
        let clean_origin = extract_origin(origin).ok_or("Invalid origin URL")?;
        let clean_user = username.trim();
        if clean_user.is_empty() || password.is_empty() {
            return Err("Username and password must not be empty".to_string());
        }
        let now = now_epoch_secs();

        // Tier 1: Attempt OS Keyring (Secret Service / mate-keyring / gnome-keyring / Keychain / DPAPI)
        // Verify immediate read-back so we never record an unreadable keyring entry.
        let keyring_verified = Self::try_keyring_save(&clean_origin, clean_user, password).is_ok()
            && Self::try_keyring_get(&clean_origin, clean_user)
                .map(|stored| stored == password)
                .unwrap_or(false);

        if keyring_verified {
            db::with_db(|conn| {
                conn.execute(
                    r#"
                    INSERT INTO credentials_meta (origin, username, backend, encrypted_password, nonce, updated_at)
                    VALUES (?1, ?2, 'os_keyring', NULL, NULL, ?3)
                    ON CONFLICT(origin, username) DO UPDATE SET
                        backend = 'os_keyring',
                        encrypted_password = NULL,
                        nonce = NULL,
                        updated_at = ?3
                    "#,
                    params![clean_origin, clean_user, now],
                )
                .map_err(|e| e.to_string())?;
                Ok(())
            })?;
            return Ok("os_keyring".to_string());
        }

        // Tier 2: Transparent fallback to local ChaCha20-Poly1305 encrypted vault
        let (ciphertext, nonce) = encrypt_password(password)?;
        db::with_db(|conn| {
            conn.execute(
                r#"
                INSERT INTO credentials_meta (origin, username, backend, encrypted_password, nonce, updated_at)
                VALUES (?1, ?2, 'local_vault', ?3, ?4, ?5)
                ON CONFLICT(origin, username) DO UPDATE SET
                    backend = 'local_vault',
                    encrypted_password = ?3,
                    nonce = ?4,
                    updated_at = ?5
                "#,
                params![clean_origin, clean_user, ciphertext, nonce, now],
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        })?;
        Ok("local_vault".to_string())
    }

    fn get_all_for_origin(&self, origin: &str) -> Result<Vec<SavedCredential>, String> {
        let clean_origin = match extract_origin(origin) {
            Some(o) => o,
            None => return Ok(Vec::new()),
        };

        let meta_rows: Vec<(String, String, Option<Vec<u8>>, Option<Vec<u8>>)> =
            db::with_db(|conn| {
                let mut stmt = conn
                    .prepare(
                        r#"
                        SELECT username, backend, encrypted_password, nonce
                        FROM credentials_meta
                        WHERE origin = ?1
                        ORDER BY updated_at DESC
                        "#,
                    )
                    .map_err(|e| e.to_string())?;

                let rows = stmt
                    .query_map(params![clean_origin], |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                    })
                    .map_err(|e| e.to_string())?;

                Ok(rows.filter_map(Result::ok).collect())
            })?;

        let mut results = Vec::new();
        for (username, backend, enc_pw, nonce) in meta_rows {
            if backend == "os_keyring" {
                if let Ok(pw) = Self::try_keyring_get(&clean_origin, &username) {
                    results.push(SavedCredential {
                        origin: clean_origin.clone(),
                        username,
                        password: pw,
                        backend,
                    });
                }
            } else if let (Some(ct), Some(n)) = (enc_pw, nonce) {
                if let Ok(pw) = decrypt_password(&ct, &n) {
                    results.push(SavedCredential {
                        origin: clean_origin.clone(),
                        username,
                        password: pw,
                        backend,
                    });
                }
            }
        }
        Ok(results)
    }

    fn delete(&self, origin: &str, username: &str) -> Result<(), String> {
        let clean_origin = extract_origin(origin).unwrap_or_else(|| origin.to_lowercase());
        Self::try_keyring_delete(&clean_origin, username);
        db::with_db(|conn| {
            conn.execute(
                "DELETE FROM credentials_meta WHERE origin = ?1 AND username = ?2",
                params![clean_origin, username],
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        })
    }
}

#[tauri::command]
pub fn save_credential(
    origin: String,
    username: String,
    password: String,
) -> Result<String, String> {
    HybridCredentialsStore::new().save(&origin, &username, &password)
}

#[tauri::command]
pub fn get_credentials_for_origin(origin: String) -> Result<Vec<CredentialSummary>, String> {
    HybridCredentialsStore::new().get_summaries_for_origin(&origin)
}

#[tauri::command]
pub fn delete_credential(origin: String, username: String) -> Result<(), String> {
    HybridCredentialsStore::new().delete(&origin, &username)
}

#[tauri::command]
pub fn get_credentials_backend_status() -> String {
    // Lightweight probe to check whether OS Secret Service / Keyring is accessible
    match keyring::Entry::new(KEYRING_SERVICE, "__probe__") {
        Ok(entry) => match entry.get_password() {
            Ok(_) | Err(keyring::Error::NoEntry) => "os_keyring".to_string(),
            Err(_) => "local_vault".to_string(),
        },
        Err(_) => "local_vault".to_string(),
    }
}
