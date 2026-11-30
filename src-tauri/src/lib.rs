use tauri::Manager;

pub mod tabs;

// Learn more about Tauri commands at https://tauri.app/develop/calling-rust/
#[tauri::command]
fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            // Set the default window icon
            if let Some(icon) = app.default_window_icon() {
                if let Some(main_window) = app.get_webview_window("main") {
                    let _ = main_window.set_icon(icon.clone());
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            greet,
            tabs::get_user_agent,
            tabs::open_tab,
            tabs::close_tab,
            tabs::navigate_tab,
            tabs::check_tls_certificate,
            tabs::allow_insecure_host
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}