//! Opt-in native harness. Ordinary builds do not compile this module.
use super::{app_quit, diagnostic};
use tauri::Manager;

fn active() -> bool {
    std::env::var_os("ARKREADER_VERIFY_HIDDEN").is_some()
}
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn hidden() -> bool {
    std::env::var("ARKREADER_VERIFY_HIDDEN").is_ok_and(|value| value != "0")
}
pub fn context(mut context: tauri::Context<tauri::Wry>) -> tauri::Context<tauri::Wry> {
    if active() {
        context.config_mut().identifier = format!("io.arkreader.verify.p{}", std::process::id());
    }
    context
}
pub fn log(event: &str, message: &str) {
    if active() {
        eprintln!(
            "ARKREADER_DIAGNOSTIC {event} {}",
            serde_json::to_string(message).unwrap_or_default()
        );
    }
}
pub fn ready(app: tauri::AppHandle) {
    if !active() || std::env::var_os("ARKREADER_VERIFY_EXIT_READY").is_none() {
        return;
    }
    if let Some(path) = std::env::var_os("ARKREADER_VERIFY_SCRIPT") {
        let result = std::fs::read_to_string(path)
            .map_err(|error| error.to_string())
            .and_then(|script| {
                app.get_webview_window("main")
                    .ok_or_else(|| "Verification window missing".to_owned())?
                    .eval(&script)
                    .map_err(|error| error.to_string())
            });
        match result {
            Ok(()) => return,
            Err(error) => diagnostic(&app, "verification_failed", &error),
        }
    }
    app_quit(app);
}
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn fatal(app: &tauri::AppHandle) -> bool {
    if !active() {
        return false;
    }
    app.state::<super::AppState>()
        .quitting
        .store(true, std::sync::atomic::Ordering::SeqCst);
    app.exit(1);
    true
}
