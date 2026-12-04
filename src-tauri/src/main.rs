#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::error::Error;

mod accounts;
mod browser;
mod injection;
mod message_cache;
mod message_polling;
mod updater;

use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem, Submenu},
    Emitter, EventTarget, Manager, Window,
};

fn main() -> Result<(), Box<dyn Error>> {
    tauri::Builder::default()
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(tauri::generate_handler![
            accounts::get_accounts,
            accounts::get_notification_settings,
            accounts::set_notification_settings,
            accounts::add_account,
            accounts::select_account,
            accounts::remove_account,
            accounts::set_language,
            accounts::acknowledge_notice,
            accounts::get_debug_capture_settings,
            accounts::set_debug_capture_enabled,
            accounts::get_debug_capture_enabled,
            accounts::report_debug_capture_observation,
            accounts::capture_index_json,
            accounts::cache_wilma_message_list,
            accounts::report_messages_view_state,
            accounts::report_message_poll_result,
            accounts::set_message_polling_online,
            accounts::clear_cached_messages,
            updater::check_for_updates,
            updater::install_update
        ])
        .setup(|app| accounts::setup(app).map_err(|error| Box::new(error) as Box<dyn Error>))
        .run(tauri::generate_context!())?;

    Ok(())
}

fn build_menu(
    app: &tauri::AppHandle,
    language: accounts::Language,
) -> tauri::Result<Menu<tauri::Wry>> {
    let finnish = language == accounts::Language::Fi;
    let (
        accounts_title,
        next_account,
        account_label,
        view_title,
        reload,
        fullscreen,
        zoom_in,
        zoom_out,
        zoom_reset,
    ) = if finnish {
        (
            "Tilit",
            "Seuraava tili",
            "Tili",
            "Näkymä",
            "Lataa Wilma uudelleen",
            "Koko näyttö",
            "Suurenna",
            "Pienennä",
            "Palauta zoomaus",
        )
    } else {
        (
            "Accounts",
            "Next account",
            "Account",
            "View",
            "Reload Wilma",
            "Toggle fullscreen",
            "Zoom in",
            "Zoom out",
            "Reset zoom",
        )
    };
    let accounts_menu = Submenu::new(app, accounts_title, true)?;
    accounts_menu.append(&MenuItem::with_id(
        app,
        "next-account",
        next_account,
        true,
        Some("Ctrl+Tab"),
    )?)?;
    accounts_menu.append(&PredefinedMenuItem::separator(app)?)?;
    for index in 1..=9 {
        accounts_menu.append(&MenuItem::with_id(
            app,
            format!("account-{index}"),
            format!("{account_label} {index}"),
            true,
            Some(format!("Ctrl+{index}")),
        )?)?;
    }

    let view_menu = Submenu::new(app, view_title, true)?;
    view_menu.append(&MenuItem::with_id(
        app,
        "reload-account",
        reload,
        true,
        Some("Ctrl+R"),
    )?)?;
    view_menu.append(&MenuItem::with_id(
        app,
        "toggle-fullscreen",
        fullscreen,
        true,
        Some("F11"),
    )?)?;
    view_menu.append(&PredefinedMenuItem::separator(app)?)?;
    view_menu.append(&MenuItem::with_id(
        app,
        "zoom-in",
        &format!("{zoom_in} (Ctrl++)"),
        true,
        Some("Ctrl+Shift+Equal"),
    )?)?;
    view_menu.append(&MenuItem::with_id(
        app,
        "zoom-out",
        &format!("{zoom_out} (Ctrl+-)"),
        true,
        Some("Ctrl+-"),
    )?)?;
    view_menu.append(&MenuItem::with_id(
        app,
        "zoom-reset",
        &format!("{zoom_reset} (Ctrl+0)"),
        true,
        Some("Ctrl+0"),
    )?)?;

    Menu::with_items(app, &[&accounts_menu, &view_menu])
}

fn dispatch_menu_event(window: &Window, event_id: String) {
    let app = window.app_handle().clone();
    let window = window.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<accounts::AppState>();
        let result = match event_id.as_str() {
            "next-account" => accounts::select_next_account(&window, &state)
                .await
                .map(Some),
            "reload-account" => accounts::reload_active_account(&window, &state)
                .await
                .map(|()| None),
            "toggle-fullscreen" => window
                .is_fullscreen()
                .map_err(accounts::AppError::from)
                .and_then(|fullscreen| {
                    window
                        .set_fullscreen(!fullscreen)
                        .map_err(accounts::AppError::from)
                })
                .map(|()| None),
            "zoom-in" => {
                accounts::adjust_active_zoom(&window, &state, accounts::ZoomAdjustment::In)
                    .await
                    .map(|()| None)
            }
            "zoom-out" => {
                accounts::adjust_active_zoom(&window, &state, accounts::ZoomAdjustment::Out)
                    .await
                    .map(|()| None)
            }
            "zoom-reset" => {
                accounts::adjust_active_zoom(&window, &state, accounts::ZoomAdjustment::Reset)
                    .await
                    .map(|()| None)
            }
            id if id.starts_with("account-") => match id[8..].parse::<usize>() {
                Ok(index) if (1..=9).contains(&index) => {
                    accounts::select_account_at(&window, &state, index - 1)
                        .await
                        .map(Some)
                }
                _ => Err(accounts::AppError::AccountNotFound),
            },
            _ => return,
        };

        match result {
            Ok(Some(response)) => {
                if let Err(error) =
                    app.emit_to(EventTarget::webview("shell"), "account-changed", response)
                {
                    eprintln!("Could not update the account switcher after a shortcut: {error}");
                }
            }
            Ok(None) => {}
            Err(error) => {
                if let Err(emit_error) = app.emit_to(
                    EventTarget::webview("shell"),
                    "shortcut-error",
                    error.to_string(),
                ) {
                    eprintln!("Shortcut action failed: {error}; notification failed: {emit_error}");
                }
            }
        }
    });
}
