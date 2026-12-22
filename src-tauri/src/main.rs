// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(target_os = "windows")]
unsafe extern "system" {
    fn FreeConsole() -> i32;
}

fn main() {
    #[cfg(target_os = "windows")]
    {
        if std::env::args().any(|a| a == "--autostart") {
            unsafe {
                FreeConsole();
            }
        }
        // Keep Edge WebView2 lean: cap V8 heap & disk/media caches and disable unused browser
        // background services (Safe Browsing, component updater, sync, extensions, MediaRouter).
        if std::env::var_os("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").is_none() {
            unsafe {
                std::env::set_var(
                    "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
                    "--js-flags=--max-old-space-size=128 --disk-cache-size=16777216 --media-cache-size=16777216 --disable-background-networking --disable-component-update --disable-domain-reliability --disable-sync --disable-extensions --no-pings --disable-features=msSmartScreenProtection,Translate,OptimizationHints,MediaRouter",
                );
            }
        }
    }
    moment_lib::run()
}
