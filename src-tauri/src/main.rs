#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::error::Error;

mod accounts;
mod appearance;
mod message_cache;
mod message_polling;
mod native;
mod updater;

fn main() -> Result<(), Box<dyn Error>> {
    let started_from_autostart =
        std::env::args_os().any(|arg| arg == std::ffi::OsStr::new("--from-autostart"));
    let window_state_flags = if started_from_autostart {
        tauri_plugin_window_state::StateFlags::SIZE
            | tauri_plugin_window_state::StateFlags::POSITION
            | tauri_plugin_window_state::StateFlags::MAXIMIZED
            | tauri_plugin_window_state::StateFlags::DECORATIONS
            | tauri_plugin_window_state::StateFlags::FULLSCREEN
    } else {
        tauri_plugin_window_state::StateFlags::all()
    };
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            accounts::show_main_window(app);
        }))
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(window_state_flags)
                .build(),
        )
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .arg("--from-autostart")
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(tauri::generate_handler![
            accounts::get_accounts,
            accounts::get_tray_popup_data,
            accounts::tray_popup_action,
            accounts::get_notification_settings,
            accounts::set_notification_settings,
            accounts::get_update_preferences,
            accounts::set_update_check_on_startup,
            accounts::add_account,
            accounts::select_account,
            accounts::remove_account,
            accounts::set_language,
            accounts::acknowledge_notice,
            accounts::clear_cached_messages,
            accounts::set_message_polling_online,
            native::authenticate_native_account,
            native::login_native_account,
            native::set_native_role,
            native::get_native_messages,
            native::get_native_message,
            native::search_cached_messages,
            native::get_native_bulletins,
            native::get_native_bulletin,
            native::get_native_overview,
            native::get_native_schedule,
            native::get_native_attendance,
            accounts::save_calendar,
            appearance::get_appearance,
            appearance::set_appearance,
            appearance::set_appearance_library,
            appearance::import_background_image,
            appearance::remove_background_image,
            appearance::export_appearance,
            appearance::import_appearance,
            updater::check_for_updates,
            updater::install_update
        ])
        .setup(move |app| {
            updater::cleanup_stale_installers();
            accounts::setup(app, started_from_autostart)
                .map_err(|error| Box::new(error) as Box<dyn Error>)
        })
        .run(tauri::generate_context!())?;

    Ok(())
}
