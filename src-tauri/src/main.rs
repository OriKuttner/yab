// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if std::env::args().any(|a| a == "--mcp-stdio") {
        yab_lib::run_mcp_stdio();
        return;
    }

    // Disable WebKitGTK DMA-BUF renderer on Linux to prevent display server freezes on X11/MATE
    #[cfg(target_os = "linux")]
    unsafe {
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");

        unsafe extern "C" {
            fn webkit_web_context_get_default() -> *mut std::ffi::c_void;
            fn webkit_web_context_set_tls_errors_policy(context: *mut std::ffi::c_void, policy: u32);
        }
        let ctx = webkit_web_context_get_default();
        if !ctx.is_null() {
            // 0 = WEBKIT_TLS_ERRORS_POLICY_IGNORE
            webkit_web_context_set_tls_errors_policy(ctx, 0);
        }
    }

    yab_lib::run()
}
