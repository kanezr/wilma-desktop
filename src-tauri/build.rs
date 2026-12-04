const APP_COMMANDS: &[&str] = &[
    "get_accounts",
    "get_notification_settings",
    "set_notification_settings",
    "add_account",
    "select_account",
    "remove_account",
    "set_language",
    "acknowledge_notice",
    "get_debug_capture_settings",
    "set_debug_capture_enabled",
    "get_debug_capture_enabled",
    "report_debug_capture_observation",
    "capture_index_json",
    "cache_wilma_message_list",
    "report_messages_view_state",
    "report_message_poll_result",
    "set_message_polling_online",
    "clear_cached_messages",
];

fn main() {
    let attributes = tauri_build::Attributes::new()
        .app_manifest(tauri_build::AppManifest::new().commands(APP_COMMANDS));
    tauri_build::try_build(attributes).expect("failed to run tauri-build");
}
