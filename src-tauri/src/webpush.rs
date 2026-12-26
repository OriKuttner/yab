use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes128Gcm, Nonce,
};
use base64::{engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD}, Engine as _};
use futures_util::StreamExt;
use hkdf::Hkdf;
use p256::{
    ecdh::diffie_hellman,
    elliptic_curve::sec1::ToEncodedPoint,
    PublicKey, SecretKey,
};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager};
use uuid::Uuid;

const RELAY_BASE_URL: &str = "https://vector.heliconbooks.com/relay";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredSubscription {
    pub sub_id: String,
    pub origin: String,
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
    pub private_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PushKeysDto {
    pub p256dh: String,
    pub auth: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PushSubscriptionDto {
    pub endpoint: String,
    pub keys: PushKeysDto,
}

#[derive(Debug, Deserialize)]
struct RegisterResponse {
    id: String,
    endpoint: String,
}

#[derive(Debug, Deserialize)]
struct RelayEvent {
    #[serde(rename = "subId")]
    sub_id: String,
    payload: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct WebPushNotificationEvent {
    pub origin: String,
    pub title: String,
    pub body: String,
    pub raw: String,
}

pub struct WebPushState {
    pub devid: String,
    pub subs_path: PathBuf,
    pub subs: Mutex<HashMap<String, StoredSubscription>>,
}

impl WebPushState {
    pub fn init(app: &AppHandle) -> Arc<Self> {
        let data_dir = app
            .path()
            .app_data_dir()
            .unwrap_or_else(|_| PathBuf::from("."));
        let _ = fs::create_dir_all(&data_dir);

        let devid_path = data_dir.join("webpush_devid.txt");
        let devid = if let Ok(existing) = fs::read_to_string(&devid_path) {
            let trimmed = existing.trim().to_string();
            if !trimmed.is_empty() {
                trimmed
            } else {
                let id = Uuid::new_v4().to_string();
                let _ = fs::write(&devid_path, &id);
                id
            }
        } else {
            let id = Uuid::new_v4().to_string();
            let _ = fs::write(&devid_path, &id);
            id
        };

        let subs_path = data_dir.join("webpush_subs.json");
        let subs: HashMap<String, StoredSubscription> = fs::read_to_string(&subs_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        Arc::new(Self {
            devid,
            subs_path,
            subs: Mutex::new(subs),
        })
    }

    fn save_subs(&self, map: &HashMap<String, StoredSubscription>) {
        if let Ok(json) = serde_json::to_string_pretty(map) {
            let _ = fs::write(&self.subs_path, json);
        }
    }
}

#[tauri::command]
pub async fn webpush_subscribe(
    state: tauri::State<'_, Arc<WebPushState>>,
    origin: String,
) -> Result<PushSubscriptionDto, String> {
    let client = reqwest::Client::new();
    let res = client
        .post(format!("{}/register", RELAY_BASE_URL))
        .json(&serde_json::json!({ "devid": state.devid }))
        .send()
        .await
        .map_err(|e| format!("Register request failed: {}", e))?;

    if !res.status().is_success() {
        return Err(format!("Register failed with status: {}", res.status()));
    }

    let reg: RegisterResponse = res
        .json()
        .await
        .map_err(|e| format!("Invalid register response: {}", e))?;

    // Generate ECDH P-256 keypair and 16-byte auth secret
    let secret_key = SecretKey::random(&mut rand::thread_rng());
    let public_key = secret_key.public_key();
    let pub_bytes = public_key.to_encoded_point(false).as_bytes().to_vec();
    let priv_bytes = secret_key.to_bytes().to_vec();

    let mut auth_bytes = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut auth_bytes);

    let p256dh = URL_SAFE_NO_PAD.encode(&pub_bytes);
    let auth = URL_SAFE_NO_PAD.encode(&auth_bytes);
    let private_key_b64 = STANDARD.encode(&priv_bytes);

    let stored = StoredSubscription {
        sub_id: reg.id.clone(),
        origin,
        endpoint: reg.endpoint.clone(),
        p256dh: p256dh.clone(),
        auth: auth.clone(),
        private_key: private_key_b64,
    };

    {
        let mut map = state.subs.lock().map_err(|e| e.to_string())?;
        map.insert(reg.id, stored);
        state.save_subs(&map);
    }

    Ok(PushSubscriptionDto {
        endpoint: reg.endpoint,
        keys: PushKeysDto { p256dh, auth },
    })
}

/// Decrypt RFC 8291 (aes128gcm) Web Push payload
fn decrypt_rfc8291(sub: &StoredSubscription, payload_b64: &str) -> Result<String, String> {
    let raw = STANDARD
        .decode(payload_b64.trim())
        .map_err(|e| format!("Base64 decode failed: {}", e))?;

    // If payload is plain UTF-8 JSON (e.g. from test curl), return directly
    if let Ok(text) = String::from_utf8(raw.clone()) {
        if text.trim_start().starts_with('{') || text.is_ascii() {
            return Ok(text);
        }
    }

    // RFC 8291 header: salt (16) + rs (4) + idlen (1) + keyid (idlen, 65 for P-256)
    if raw.len() < 21 {
        return Err("Payload too short for RFC 8291".into());
    }
    let salt = &raw[0..16];
    let id_len = raw[20] as usize;
    if raw.len() < 21 + id_len {
        return Err("Invalid RFC 8291 keyid length".into());
    }
    let server_pub_bytes = &raw[21..21 + id_len];
    let ciphertext = &raw[21 + id_len..];

    let priv_bytes = STANDARD
        .decode(&sub.private_key)
        .map_err(|e| format!("Invalid stored private key: {}", e))?;
    let secret_key = SecretKey::from_slice(&priv_bytes)
        .map_err(|e| format!("Invalid P-256 secret key: {}", e))?;
    let server_pub = PublicKey::from_sec1_bytes(server_pub_bytes)
        .map_err(|e| format!("Invalid server public key: {}", e))?;

    let shared = diffie_hellman(secret_key.to_nonzero_scalar(), server_pub.as_affine());
    let auth_bytes = URL_SAFE_NO_PAD
        .decode(&sub.auth)
        .map_err(|e| format!("Invalid auth secret: {}", e))?;
    let ua_pub_bytes = URL_SAFE_NO_PAD
        .decode(&sub.p256dh)
        .map_err(|e| format!("Invalid p256dh: {}", e))?;

    // PRK_key = HKDF-Extract(auth_secret, shared_secret)
    let hk_auth = Hkdf::<Sha256>::new(Some(&auth_bytes), shared.raw_secret_bytes());
    let mut key_info = Vec::with_capacity(14 + ua_pub_bytes.len() + server_pub_bytes.len());
    key_info.extend_from_slice(b"WebPush: info\0");
    key_info.extend_from_slice(&ua_pub_bytes);
    key_info.extend_from_slice(server_pub_bytes);

    let mut ikm = [0u8; 32];
    hk_auth
        .expand(&key_info, &mut ikm)
        .map_err(|_| "HKDF expand IKM failed")?;

    let hk_payload = Hkdf::<Sha256>::new(Some(salt), &ikm);
    let mut cek = [0u8; 16];
    hk_payload
        .expand(b"Content-Encoding: aes128gcm\0", &mut cek)
        .map_err(|_| "HKDF expand CEK failed")?;

    let mut nonce_bytes = [0u8; 12];
    hk_payload
        .expand(b"Content-Encoding: nonce\0", &mut nonce_bytes)
        .map_err(|_| "HKDF expand nonce failed")?;

    let cipher = Aes128Gcm::new_from_slice(&cek).map_err(|_| "Invalid AES key")?;
    let nonce = Nonce::from_slice(&nonce_bytes);
    let mut plaintext = cipher
        .decrypt(nonce, ciphertext)
        .map_err(|_| "AES-GCM decryption failed")?;

    // Strip RFC 8291 padding delimiter (0x02 followed by trailing 0x00s)
    while plaintext.last() == Some(&0) {
        plaintext.pop();
    }
    if plaintext.last() == Some(&2) {
        plaintext.pop();
    }

    String::from_utf8(plaintext).map_err(|e| format!("Invalid UTF-8 plaintext: {}", e))
}

fn md5_or_simple_hash(s: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut hasher);
    hasher.finish()
}

pub fn start_sse_listener(app: AppHandle, state: Arc<WebPushState>) {
    tauri::async_runtime::spawn(async move {
        let client = reqwest::Client::new();
        let sse_url = format!("{}/events/{}", RELAY_BASE_URL, state.devid);

        loop {
            match client.get(&sse_url).send().await {
                Ok(resp) if resp.status().is_success() => {
                    let mut stream = resp.bytes_stream();
                    let mut buf = String::new();
                    let mut current_event = String::new();

                    while let Some(chunk_res) = stream.next().await {
                        match chunk_res {
                            Ok(bytes) => {
                                buf.push_str(&String::from_utf8_lossy(&bytes));
                                while let Some(pos) = buf.find('\n') {
                                    let line = buf[..pos].trim_end_matches('\r').to_string();
                                    buf.drain(..=pos);

                                    if let Some(ev) = line.strip_prefix("event:") {
                                        current_event = ev.trim().to_string();
                                    } else if let Some(data_str) = line.strip_prefix("data:") {
                                        if current_event == "webpush" {
                                            if let Ok(ev_data) =
                                                serde_json::from_str::<RelayEvent>(data_str.trim())
                                            {
                                                let sub_opt = state
                                                    .subs
                                                    .lock()
                                                    .ok()
                                                    .and_then(|m| m.get(&ev_data.sub_id).cloned());

                                                if let Some(sub) = sub_opt {
                                                    if let Ok(plain) =
                                                        decrypt_rfc8291(&sub, &ev_data.payload)
                                                    {
                                                        let (title, body) = if let Ok(v) =
                                                            serde_json::from_str::<serde_json::Value>(
                                                                &plain,
                                                            ) {
                                                            (
                                                                v["title"]
                                                                    .as_str()
                                                                    .unwrap_or("Notification")
                                                                    .to_string(),
                                                                v["body"]
                                                                    .as_str()
                                                                    .unwrap_or(&plain)
                                                                    .to_string(),
                                                            )
                                                        } else {
                                                            ("Notification".to_string(), plain.clone())
                                                        };

                                                        let icon_opt = serde_json::from_str::<serde_json::Value>(&plain)
                                                            .ok()
                                                            .and_then(|v| v["icon"].as_str().map(|s| s.to_string()));

                                                        let resolved_icon = match icon_opt {
                                                            Some(ref url) if url.starts_with("http://") || url.starts_with("https://") => {
                                                                let hash = format!("{:x}", md5_or_simple_hash(url));
                                                                let icon_path = std::env::temp_dir().join(format!("yab_wp_icon_{}.png", hash));
                                                                if !icon_path.exists() {
                                                                    if let Ok(r) = client.get(url).send().await {
                                                                        if let Ok(bytes) = r.bytes().await {
                                                                            let _ = fs::write(&icon_path, &bytes);
                                                                        }
                                                                    }
                                                                }
                                                                Some(icon_path.to_string_lossy().to_string())
                                                            }
                                                            other => other,
                                                        };

                                                        let mut cmd = std::process::Command::new("notify-send");
                                                        if let Some(icon) = resolved_icon {
                                                            cmd.arg("-i").arg(icon);
                                                        }
                                                        let _ = cmd.arg(&title).arg(&body).spawn();

                                                        let _ = app.emit(
                                                            "webpush-notification",
                                                            WebPushNotificationEvent {
                                                                origin: sub.origin,
                                                                title,
                                                                body,
                                                                raw: plain,
                                                            },
                                                        );
                                                    }
                                                }
                                            }
                                        }
                                    } else if line.is_empty() {
                                        current_event.clear();
                                    }
                                }
                            }
                            Err(_) => break,
                        }
                    }
                }
                _ => {}
            }
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        }
    });
}

pub const WEBPUSH_POLYFILL_SCRIPT: &str = r#"
(function() {
    if (window.__yabWebPushPatched) return;
    window.__yabWebPushPatched = true;

    const pending = new Map();
    let reqCounter = 1;

    window.__yabWebPushResolve = function(id, resultJson, errMsg) {
        const entry = pending.get(id);
        if (!entry) return;
        pending.delete(id);
        if (errMsg) {
            entry.reject(new Error(errMsg));
        } else {
            const sub = JSON.parse(resultJson);
            entry.resolve({
                endpoint: sub.endpoint,
                expirationTime: null,
                options: entry.options || {},
                getKey: function(name) {
                    const b64 = name === 'p256dh' ? sub.keys.p256dh : (name === 'auth' ? sub.keys.auth : null);
                    if (!b64) return null;
                    const pad = b64.replace(/-/g, '+').replace(/_/g, '/');
                    const bin = atob(pad);
                    const bytes = new Uint8Array(bin.length);
                    for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
                    return bytes.buffer;
                },
                toJSON: function() {
                    return { endpoint: sub.endpoint, keys: sub.keys };
                },
                unsubscribe: async function() { return true; }
            });
        }
    };

    function callNativeSubscribe(options) {
        return fetch('yab://webpush/subscribe?origin=' + encodeURIComponent(window.location.origin)).then(function(r) {
            if (!r.ok) throw new Error('WebPush subscribe failed: ' + r.status);
            return r.json();
        }).then(function(sub) {
            return {
                endpoint: sub.endpoint,
                expirationTime: null,
                options: options || {},
                getKey: function(name) {
                    const b64 = name === 'p256dh' ? sub.keys.p256dh : (name === 'auth' ? sub.keys.auth : null);
                    if (!b64) return null;
                    const pad = b64.replace(/-/g, '+').replace(/_/g, '/');
                    const bin = atob(pad);
                    const bytes = new Uint8Array(bin.length);
                    for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
                    return bytes.buffer;
                },
                toJSON: function() {
                    return { endpoint: sub.endpoint, keys: sub.keys };
                },
                unsubscribe: async function() { return true; }
            };
        });
    }

    const pushManagerObj = {
        subscribe: function(options) {
            return callNativeSubscribe(options);
        },
        getSubscription: async function() {
            return null;
        },
        permissionState: async function() {
            return 'granted';
        }
    };

    if (typeof ServiceWorkerRegistration !== 'undefined') {
        Object.defineProperty(ServiceWorkerRegistration.prototype, 'pushManager', {
            configurable: true,
            get: function() {
                return pushManagerObj;
            }
        });
    }

    const fakeReg = { pushManager: pushManagerObj, scope: window.location.origin + '/' };
    if (typeof navigator !== 'undefined') {
        if (!navigator.serviceWorker) {
            Object.defineProperty(navigator, 'serviceWorker', {
                configurable: true,
                value: {
                    ready: Promise.resolve(fakeReg),
                    register: async function() { return fakeReg; },
                    getRegistration: async function() { return fakeReg; },
                    getRegistrations: async function() { return [fakeReg]; }
                }
            });
        } else if (typeof ServiceWorkerContainer !== 'undefined') {
            Object.defineProperty(ServiceWorkerContainer.prototype, 'ready', {
                configurable: true,
                get: function() { return Promise.resolve(fakeReg); }
            });
        }
    }
})();
"#;

#[cfg(target_os = "linux")]
pub fn setup_webpush_bridge(
    ucm: &webkit2gtk::UserContentManager,
    app: AppHandle,
    wv: webkit2gtk::WebView,
) {
    use webkit2gtk::{UserContentManagerExt, WebViewExt};
    ucm.register_script_message_handler("webpush");
    ucm.connect_script_message_received(Some("webpush"), move |_, js_val| {
        let raw = js_val
            .js_value()
            .map(|v| v.to_string())
            .unwrap_or_default();
        if let Ok(req) = serde_json::from_str::<serde_json::Value>(&raw) {
            let req_id = req["id"].as_u64().unwrap_or(0);
            let origin = req["origin"].as_str().unwrap_or("").to_string();
            let app_clone = app.clone();
            let wv_clone = wv.clone();

            glib::MainContext::default().spawn_local(async move {
                let state = app_clone.state::<Arc<WebPushState>>();
                let res = webpush_subscribe(state, origin).await;
                let js = match res {
                    Ok(sub) => {
                        let json = serde_json::to_string(&sub).unwrap_or_default();
                        let escaped = serde_json::to_string(&json).unwrap_or_default();
                        format!("window.__yabWebPushResolve({}, {}, null);", req_id, escaped)
                    }
                    Err(e) => {
                        let escaped_err = serde_json::to_string(&e).unwrap_or_default();
                        format!("window.__yabWebPushResolve({}, null, {});", req_id, escaped_err)
                    }
                };
                wv_clone.evaluate_javascript(&js, None, None, None::<&webkit2gtk::gio::Cancellable>, |_| {});
            });
        }
    });
}

#[cfg(target_os = "linux")]
pub fn register_webpush_uri_scheme(ctx: &webkit2gtk::WebContext, app: AppHandle) {
    use webkit2gtk::{SecurityManagerExt, URISchemeRequestExt, WebContextExt};
    if let Some(sec) = ctx.security_manager() {
        sec.register_uri_scheme_as_secure("yab");
        sec.register_uri_scheme_as_cors_enabled("yab");
    }
    ctx.register_uri_scheme("yab", move |req| {
        let uri_str = req.uri().map(|u| u.to_string()).unwrap_or_default();
        if uri_str.starts_with("yab://webpush/subscribe") {
            let origin = url::Url::parse(&uri_str)
                .ok()
                .and_then(|u| {
                    u.query_pairs()
                        .find(|(k, _)| k == "origin")
                        .map(|(_, v)| v.to_string())
                })
                .unwrap_or_default();
            let app_clone = app.clone();
            let req_clone = req.clone();
            glib::MainContext::default().spawn_local(async move {
                let res = tauri::async_runtime::spawn(async move {
                    let state = app_clone.state::<Arc<WebPushState>>();
                    webpush_subscribe(state, origin).await
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
                let body = match res {
                    Ok(sub) => serde_json::to_string(&sub).unwrap_or_default(),
                    Err(e) => serde_json::json!({ "error": e }).to_string(),
                };
                let bytes = glib::Bytes::from_owned(body.into_bytes());
                let len = bytes.len() as i64;
                let stream = webkit2gtk::gio::MemoryInputStream::from_bytes(&bytes);
                let resp = webkit2gtk::URISchemeResponse::new(&stream, len);
                use webkit2gtk::URISchemeResponseExt;
                resp.set_content_type("application/json");
                resp.set_status(200, Some("OK"));
                let headers = soup::MessageHeaders::new(soup::MessageHeadersType::Response);
                headers.append("Access-Control-Allow-Origin", "*");
                resp.set_http_headers(headers);
                req_clone.finish_with_response(&resp);
            });
        }
    });
}
