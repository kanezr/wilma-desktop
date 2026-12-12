const APP_COMMANDS: &[&str] = &[
    "get_accounts",
    "get_tray_popup_data",
    "tray_popup_action",
    "get_notification_settings",
    "set_notification_settings",
    "get_update_preferences",
    "set_update_check_on_startup",
    "add_account",
    "select_account",
    "remove_account",
    "set_language",
    "acknowledge_notice",
    "clear_cached_messages",
    "set_message_polling_online",
    "authenticate_native_account",
    "login_native_account",
    "logout_native_account",
    "set_native_role",
    "get_native_messages",
    "get_native_message",
    "search_cached_messages",
    "get_native_bulletins",
    "get_native_bulletin",
    "get_native_overview",
    "get_native_schedule",
    "get_native_attendance",
    "save_calendar",
    "get_appearance",
    "set_appearance",
    "import_background_image",
    "remove_background_image",
    "export_appearance",
    "import_appearance",
];

fn main() {
    let attributes = tauri_build::Attributes::new()
        .app_manifest(tauri_build::AppManifest::new().commands(APP_COMMANDS));
    tauri_build::try_build(attributes).expect("failed to run tauri-build");
}
