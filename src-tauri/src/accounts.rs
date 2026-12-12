use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex as StdMutex, OnceLock,
    },
    time::{Duration, Instant},
};

use chrono::{Local, NaiveDate, NaiveTime};
use serde::{Deserialize, Serialize};
use tauri::{
    async_runtime::Mutex,
    image::Image,
    tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, EventTarget, Manager, PhysicalPosition, State, Webview, WebviewBuilder,
    WebviewUrl, WebviewWindow, WebviewWindowBuilder, Window, WindowEvent,
};
use tauri_plugin_autostart::ManagerExt as AutostartManagerExt;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_notification::NotificationExt;
use thiserror::Error;
use time::OffsetDateTime;
use url::Url;
use uuid::Uuid;

const INITIAL_WINDOW_WIDTH: f64 = 1200.0;
const INITIAL_WINDOW_HEIGHT: f64 = 800.0;
const MAX_ACCOUNT_LABEL_CHARS: usize = 120;
const TRAY_POPUP_LABEL: &str = "tray-quick-look";

#[derive(Debug, Error)]
pub enum AppError {
    #[error("Local account data operation failed: {0}")]
    Io(#[from] io::Error),
    #[error("Account data could not be read: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Tauri operation failed: {0}")]
    Tauri(#[from] tauri::Error),
    #[error("Enter a valid HTTPS Wilma URL without embedded credentials, query parameters, or a fragment.")]
    InvalidWilmaUrl,
    #[error("Choose a school from the built-in Wilma directory.")]
    UnsupportedWilmaSchool,
    #[error("The built-in Wilma school directory is invalid: {0}")]
    InvalidSchoolDirectory(String),
    #[error("This saved account is not in the built-in Wilma directory.")]
    UnsupportedSavedAccount,
    #[error("Enter an account label between 1 and 120 characters.")]
    InvalidAccountLabel,
    #[error("The account identifier is invalid.")]
    InvalidAccountId,
    #[error("The requested account does not exist.")]
    AccountNotFound,
    #[error("The stored account list contains invalid or duplicate accounts.")]
    InvalidAccountStore,
    #[error("The saved application settings are invalid.")]
    InvalidSettings,
    #[error(transparent)]
    Appearance(#[from] crate::appearance::AppearanceError),
    #[error("This command is only available to the desktop shell.")]
    UnauthorizedWebview,
    #[error("The main application window is unavailable.")]
    MainWindowUnavailable,
    #[error("The selected calendar export path is invalid: {0}")]
    InvalidCalendarExportPath(String),
    #[error("Could not finish saving the account because cleanup also failed: {0}")]
    AddRollbackFailed(String),
    #[error("Could not restore the previous language settings: {0}")]
    SettingsRollbackFailed(String),
    #[error(transparent)]
    MessageCache(#[from] crate::message_cache::MessageCacheError),
    #[error("The message-cache task could not complete: {0}")]
    MessageCacheTaskFailed(String),
    #[error("The notification plugin could not be initialized: {0}")]
    Notification(String),
    #[error("Windows startup registration failed: {0}")]
    Autostart(String),
    #[error("Windows startup registration rollback failed after saving settings failed: {0}")]
    AutostartRollback(String),
    #[error("The local tray icon state is unavailable.")]
    TrayStateUnavailable,
    #[error("The tray quick-look window is unavailable.")]
    TrayPopupUnavailable,
    #[error("The operating system credential manager failed: {0}")]
    CredentialStore(String),
    #[error("Enter a quiet-hours time in 24-hour HH:MM format.")]
    InvalidQuietHoursTime,
    #[error("Quiet-hours start and end times must be different.")]
    InvalidQuietHoursRange,
    #[error("Local time is unavailable, so the notification was skipped: {0}")]
    LocalTimeUnavailable(String),
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: Uuid,
    pub label: String,
    pub url: String,
}

#[derive(Deserialize)]
struct WilmaDirectoryEntry {
    name: String,
    url: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountsResponse {
    pub accounts: Vec<Account>,
    pub active_id: Option<Uuid>,
    pub language: Language,
    pub notice_acknowledged: bool,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    En,
    Fi,
    Sv,
}

#[derive(Default)]
struct AccountStore {
    accounts: Vec<Account>,
    active_id: Option<Uuid>,
    language: Language,
    notice_acknowledged: bool,
    notification_preferences: NotificationPreferences,
    update_preferences: UpdatePreferences,
    appearance: HashMap<Uuid, crate::appearance::AppearanceSettings>,
    appearance_libraries: HashMap<Uuid, crate::appearance::AppearanceLibrary>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct PersistedSettings {
    active_id: Option<Uuid>,
    language: Language,
    notice_acknowledged: bool,
    notification_preferences: NotificationPreferences,
    update_preferences: UpdatePreferences,
    appearance: HashMap<Uuid, crate::appearance::AppearanceSettings>,
    appearance_libraries: HashMap<Uuid, crate::appearance::AppearanceLibrary>,
}

pub struct AppState {
    store: Mutex<AccountStore>,
    accounts_file: PathBuf,
    settings_file: PathBuf,
    message_cache_dir: PathBuf,
    message_poller: crate::message_polling::MessagePoller,
    minimize_to_tray: AtomicBool,
    tray_icon: StdMutex<Option<TrayIcon>>,
    tray_quick_look: Mutex<TrayQuickLookCache>,
}

#[derive(Default)]
struct TrayQuickLookCache {
    account_id: Option<Uuid>,
    date: Option<NaiveDate>,
    refreshed_at: Option<Instant>,
    retry_after: Option<Duration>,
    awaiting_session: bool,
    snapshot: Option<TrayQuickLook>,
}

#[derive(Clone)]
struct TrayQuickLook {
    lessons: Option<Vec<TrayQuickLookLesson>>,
    unread_count: Option<usize>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TrayQuickLookLesson {
    start: NaiveTime,
    end: NaiveTime,
    subject: String,
    rooms: Vec<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TrayPopupAccount {
    id: Uuid,
    label: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrayPopupData {
    language: Language,
    accounts: Vec<TrayPopupAccount>,
    active_id: Option<Uuid>,
    online: bool,
    expired_account_ids: Vec<Uuid>,
    lessons: Option<Vec<TrayQuickLookLesson>>,
    unread_count: Option<usize>,
    notifications_paused: bool,
    minimize_to_tray: bool,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum TrayPopupAction {
    Close,
    Open,
    Quit,
    SelectAccount { account_id: Uuid },
    ToggleNotifications,
    ToggleMinimizeToTray,
}

impl AppState {
    pub(crate) fn message_cache_dir(&self) -> PathBuf {
        self.message_cache_dir.clone()
    }

    pub(crate) async fn account_url(&self, id: Uuid) -> Result<String, AppError> {
        let store = self.store.lock().await;
        let account = store
            .accounts
            .iter()
            .find(|account| account.id == id)
            .ok_or(AppError::AccountNotFound)?;
        if !is_listed_wilma_url(&account.url)? {
            return Err(AppError::UnsupportedSavedAccount);
        }
        Ok(account.url.clone())
    }

    pub(crate) async fn appearance_settings(
        &self,
        id: Uuid,
    ) -> Result<crate::appearance::AppearanceSettings, AppError> {
        let store = self.store.lock().await;
        if !store.accounts.iter().any(|account| account.id == id) {
            return Err(AppError::AccountNotFound);
        }
        Ok(store.appearance.get(&id).cloned().unwrap_or_default())
    }

    pub(crate) async fn appearance_library(
        &self,
        id: Uuid,
    ) -> Result<crate::appearance::AppearanceLibrary, AppError> {
        let mut store = self.store.lock().await;
        if !store.accounts.iter().any(|account| account.id == id) {
            return Err(AppError::AccountNotFound);
        }
        if let Some(library) = store.appearance_libraries.get(&id) {
            return Ok(library.clone());
        }

        let previous_settings = store.appearance.get(&id).cloned();
        if let Some(settings) = previous_settings.as_ref() {
            crate::appearance::validate_settings(settings)?;
        }
        let library =
            crate::appearance::AppearanceLibrary::from_existing(previous_settings.clone());
        let active_settings = library
            .active_settings()
            .cloned()
            .ok_or(AppError::InvalidSettings)?;
        store.appearance.insert(id, active_settings);
        store.appearance_libraries.insert(id, library.clone());
        if let Err(error) = persist_settings(&self.settings_file, &store) {
            if let Some(previous) = previous_settings {
                store.appearance.insert(id, previous);
            } else {
                store.appearance.remove(&id);
            }
            store.appearance_libraries.remove(&id);
            return Err(error);
        }
        Ok(library)
    }

    pub(crate) async fn set_appearance_settings(
        &self,
        id: Uuid,
        appearance: crate::appearance::AppearanceSettings,
    ) -> Result<(), AppError> {
        let mut store = self.store.lock().await;
        if !store.accounts.iter().any(|account| account.id == id) {
            return Err(AppError::AccountNotFound);
        }
        let previous = store.appearance.get(&id).cloned();
        let previous_library = store.appearance_libraries.get(&id).cloned();
        let mut updated_library = previous_library.clone();
        if let Some(library) = updated_library.as_mut() {
            library.update_active_settings(appearance.clone())?;
        }
        store.appearance.insert(id, appearance);
        if let Some(library) = updated_library {
            store.appearance_libraries.insert(id, library);
        }
        if let Err(error) = persist_settings(&self.settings_file, &store) {
            if let Some(previous) = previous {
                store.appearance.insert(id, previous);
            } else {
                store.appearance.remove(&id);
            }
            if let Some(previous) = previous_library {
                store.appearance_libraries.insert(id, previous);
            }
            return Err(error);
        }
        Ok(())
    }

    pub(crate) async fn set_appearance_library(
        &self,
        id: Uuid,
        library: crate::appearance::AppearanceLibrary,
    ) -> Result<(), AppError> {
        let mut store = self.store.lock().await;
        if !store.accounts.iter().any(|account| account.id == id) {
            return Err(AppError::AccountNotFound);
        }
        let active_settings = library
            .active_settings()
            .cloned()
            .ok_or(AppError::InvalidSettings)?;
        let previous_settings = store.appearance.get(&id).cloned();
        let previous_library = store.appearance_libraries.get(&id).cloned();
        store.appearance.insert(id, active_settings);
        store.appearance_libraries.insert(id, library);
        if let Err(error) = persist_settings(&self.settings_file, &store) {
            if let Some(previous) = previous_settings {
                store.appearance.insert(id, previous);
            } else {
                store.appearance.remove(&id);
            }
            if let Some(previous) = previous_library {
                store.appearance_libraries.insert(id, previous);
            } else {
                store.appearance_libraries.remove(&id);
            }
            return Err(error);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct NotificationPreferences {
    messages_enabled: bool,
    account_enabled: HashMap<Uuid, bool>,
    quiet_hours_enabled: bool,
    quiet_hours_start: u16,
    quiet_hours_end: u16,
    minimize_to_tray: bool,
    start_with_windows: bool,
    paused: bool,
}

impl Default for NotificationPreferences {
    fn default() -> Self {
        Self {
            messages_enabled: true,
            account_enabled: HashMap::new(),
            quiet_hours_enabled: false,
            quiet_hours_start: 22 * 60,
            quiet_hours_end: 7 * 60,
            minimize_to_tray: true,
            start_with_windows: false,
            paused: false,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct UpdatePreferences {
    check_on_startup: bool,
}

impl Default for UpdatePreferences {
    fn default() -> Self {
        Self {
            check_on_startup: true,
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePreferencesResponse {
    check_on_startup: bool,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationSettingsInput {
    messages_enabled: bool,
    minimize_to_tray: bool,
    start_with_windows: bool,
    quiet_hours_enabled: bool,
    quiet_hours_start: String,
    quiet_hours_end: String,
    paused: bool,
    account_enabled: HashMap<String, bool>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct NotificationAccountSetting {
    id: Uuid,
    label: String,
    enabled: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationSettingsResponse {
    messages_enabled: bool,
    minimize_to_tray: bool,
    start_with_windows: bool,
    quiet_hours_enabled: bool,
    quiet_hours_start: String,
    quiet_hours_end: String,
    paused: bool,
    accounts: Vec<NotificationAccountSetting>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct MessageCacheUpdate {
    account_label: String,
    received: usize,
    stored: usize,
    total_cached: u64,
    skipped: usize,
    invalid_optional_fields: usize,
    new_messages: usize,
    baseline: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct MessagePollFailure {
    account_label: String,
    retry_seconds: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClearMessageCacheResponse {
    account_label: String,
    cleared: u64,
}

pub fn setup(app: &mut tauri::App, started_from_autostart: bool) -> Result<(), AppError> {
    let app_data_dir = app.path().app_local_data_dir()?;
    fs::create_dir_all(&app_data_dir)?;
    let message_cache_dir = app_data_dir.join("wilma-cache").join("messages");
    let accounts_file = app_data_dir.join("accounts.json");
    let settings_file = app_data_dir.join("settings.json");
    let mut accounts = load_accounts(&accounts_file)?;
    let unremembered_account_ids =
        prune_unremembered_accounts(&mut accounts, crate::native::has_remembered_credentials)?;
    let mut settings = load_settings(&settings_file, &accounts)?;
    let account_ids = accounts
        .iter()
        .map(|account| account.id)
        .collect::<HashSet<_>>();
    settings
        .notification_preferences
        .account_enabled
        .retain(|id, _| account_ids.contains(id));
    settings.appearance.retain(|id, _| account_ids.contains(id));
    for appearance in settings.appearance.values() {
        crate::appearance::validate_settings(appearance).map_err(|_| AppError::InvalidSettings)?;
    }
    settings
        .appearance_libraries
        .retain(|id, _| account_ids.contains(id));
    for library in settings.appearance_libraries.values() {
        crate::appearance::validate_library(library).map_err(|_| AppError::InvalidSettings)?;
    }
    if settings
        .active_id
        .is_some_and(|id| !accounts.iter().any(|account| account.id == id))
    {
        settings.active_id = None;
    }
    let store = AccountStore {
        accounts: accounts.clone(),
        active_id: settings.active_id,
        language: settings.language,
        notice_acknowledged: settings.notice_acknowledged,
        notification_preferences: settings.notification_preferences,
        update_preferences: settings.update_preferences,
        appearance: settings.appearance,
        appearance_libraries: settings.appearance_libraries,
    };
    let notification_preferences = store.notification_preferences.clone();
    let minimize_to_tray = notification_preferences.minimize_to_tray;
    let start_hidden = started_from_autostart && notification_preferences.start_with_windows;
    let autolaunch = app.autolaunch();
    let autolaunch_enabled = autolaunch
        .is_enabled()
        .map_err(|error| AppError::Autostart(error.to_string()))?;
    if autolaunch_enabled != notification_preferences.start_with_windows {
        if notification_preferences.start_with_windows {
            autolaunch
                .enable()
                .map_err(|error| AppError::Autostart(error.to_string()))?;
        } else {
            autolaunch
                .disable()
                .map_err(|error| AppError::Autostart(error.to_string()))?;
        }
    }
    if !app.manage(crate::native::NativeState::default()) {
        return Err(AppError::InvalidAccountStore);
    }
    for id in unremembered_account_ids {
        crate::native::remove_saved_credentials(id)?;
        crate::message_cache::remove_account_cache(&message_cache_dir, id)?;
        crate::appearance::remove_account_assets(&app_data_dir, id)?;
    }
    persist_accounts(&accounts_file, &accounts)?;
    persist_settings(&settings_file, &store)?;
    if !app.manage(AppState {
        store: Mutex::new(store),
        accounts_file,
        settings_file,
        message_cache_dir,
        message_poller: crate::message_polling::MessagePoller::default(),
        minimize_to_tray: AtomicBool::new(minimize_to_tray),
        tray_icon: StdMutex::new(None),
        tray_quick_look: Mutex::new(TrayQuickLookCache::default()),
    }) {
        return Err(AppError::InvalidAccountStore);
    }
    register_notification_action_handler(app.handle().clone())?;

    let window = Window::builder(app, "main")
        .title("Wilma Desktop")
        .inner_size(INITIAL_WINDOW_WIDTH, INITIAL_WINDOW_HEIGHT)
        .min_inner_size(800.0, 600.0)
        .decorations(false)
        .visible(!start_hidden)
        .build()?;
    window.set_decorations(false)?;
    let close_app = app.handle().clone();
    let close_window = window.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            if close_app
                .state::<AppState>()
                .minimize_to_tray
                .load(Ordering::Relaxed)
            {
                api.prevent_close();
                let hide_app = close_app.clone();
                let hide_window = close_window.clone();
                if let Err(error) = close_app.run_on_main_thread(move || {
                    if let Err(error) = hide_window.hide() {
                        emit_native_status(
                            &hide_app,
                            format!("Could not minimize the window to the tray: {error}"),
                        );
                    }
                }) {
                    emit_native_status(
                        &close_app,
                        format!("Could not schedule minimizing the window to the tray: {error}"),
                    );
                }
            }
        }
    });

    let shell = WebviewBuilder::new("shell", WebviewUrl::App("index.html".into()))
        .auto_resize()
        .focused(true);
    let shell_size: tauri::LogicalSize<f64> =
        window.inner_size()?.to_logical(window.scale_factor()?);
    window.add_child(shell, tauri::LogicalPosition::new(0.0, 0.0), shell_size)?;

    let tray_popup = WebviewWindowBuilder::new(
        app,
        TRAY_POPUP_LABEL,
        WebviewUrl::App("index.html?tray".into()),
    )
    .title("Wilma Desktop")
    .inner_size(380.0, 560.0)
    .min_inner_size(340.0, 420.0)
    .max_inner_size(440.0, 680.0)
    .decorations(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .resizable(false)
    .visible(false)
    .build()?;
    tray_popup.hide()?;
    let popup_for_events = tray_popup.clone();
    let popup_app = app.handle().clone();
    tray_popup.on_window_event(move |event| match event {
        WindowEvent::Focused(false) => {
            if let Err(error) = popup_for_events.hide() {
                emit_native_status(
                    &popup_app,
                    format!("Could not hide the tray quick-look: {error}"),
                );
            }
        }
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            if let Err(error) = popup_for_events.hide() {
                emit_native_status(
                    &popup_app,
                    format!("Could not close the tray quick-look: {error}"),
                );
            }
        }
        _ => {}
    });
    let tray_icon = TrayIconBuilder::with_id("wilma-tray")
        .icon(badged_tray_image(0))
        .tooltip("Wilma Desktop")
        .on_tray_icon_event(|tray, event| match event {
            TrayIconEvent::Click {
                position,
                button,
                button_state: MouseButtonState::Up,
                ..
            } if matches!(button, MouseButton::Left | MouseButton::Right) => {
                toggle_tray_popup(tray.app_handle(), position);
            }
            TrayIconEvent::DoubleClick {
                position,
                button: MouseButton::Left,
                ..
            } => {
                show_tray_popup(tray.app_handle(), position);
            }
            _ => {}
        })
        .build(app)?;
    {
        let state = app.state::<AppState>();
        *state
            .tray_icon
            .lock()
            .map_err(|_| AppError::TrayStateUnavailable)? = Some(tray_icon);
    }

    start_message_poll_scheduler(app.handle().clone());
    start_tray_refresh_scheduler(app.handle().clone());
    let tray_app = app.handle().clone();
    tauri::async_runtime::spawn(async move {
        let state = tray_app.state::<AppState>();
        if let Err(error) = refresh_tray(&tray_app, &state).await {
            emit_native_status(
                &tray_app,
                format!("Could not refresh the system tray: {error}"),
            );
        }
    });
    Ok(())
}

#[tauri::command]
pub async fn get_accounts(
    webview: Webview,
    state: State<'_, AppState>,
) -> Result<AccountsResponse, AppError> {
    ensure_shell(&webview)?;
    let store = state.store.lock().await;
    Ok(AccountsResponse {
        accounts: store.accounts.clone(),
        active_id: store.active_id,
        language: store.language,
        notice_acknowledged: store.notice_acknowledged,
    })
}

#[tauri::command]
pub async fn get_tray_popup_data(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
) -> Result<TrayPopupData, AppError> {
    ensure_tray_popup(&webview)?;
    let (accounts, active_id, language, preferences) = {
        let store = state.store.lock().await;
        (
            store.accounts.clone(),
            store.active_id,
            store.language,
            store.notification_preferences.clone(),
        )
    };
    let quick_look =
        refresh_tray_quick_look(&app, &state, active_id, Local::now().date_naive()).await;
    let account_ids = accounts
        .iter()
        .map(|account| account.id)
        .collect::<Vec<_>>();
    let (online, expired_accounts) = state.message_poller.status(&account_ids).await;
    Ok(TrayPopupData {
        language,
        accounts: accounts
            .into_iter()
            .map(|account| TrayPopupAccount {
                id: account.id,
                label: account.label,
            })
            .collect(),
        active_id,
        online,
        expired_account_ids: expired_accounts.into_iter().collect(),
        lessons: quick_look
            .as_ref()
            .and_then(|quick_look| quick_look.lessons.clone()),
        unread_count: quick_look.and_then(|quick_look| quick_look.unread_count),
        notifications_paused: preferences.paused,
        minimize_to_tray: preferences.minimize_to_tray,
    })
}

#[tauri::command]
pub async fn tray_popup_action(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    action: TrayPopupAction,
) -> Result<(), AppError> {
    ensure_tray_popup(&webview)?;
    match action {
        TrayPopupAction::Close => hide_tray_popup(&app)?,
        TrayPopupAction::Open => {
            hide_tray_popup(&app)?;
            show_main_window(&app);
        }
        TrayPopupAction::Quit => app.exit(0),
        TrayPopupAction::SelectAccount { account_id } => {
            hide_tray_popup(&app)?;
            select_account_from_tray(&app, &state, account_id).await?;
        }
        TrayPopupAction::ToggleNotifications => {
            toggle_tray_preference(&app, &state, "tray-pause-notifications").await?;
        }
        TrayPopupAction::ToggleMinimizeToTray => {
            toggle_tray_preference(&app, &state, "tray-minimize-to-tray").await?;
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn save_calendar(
    app: AppHandle,
    webview: Webview,
    calendar: String,
) -> Result<bool, AppError> {
    ensure_shell(&webview)?;
    let Some(path) = app
        .dialog()
        .file()
        .add_filter("iCalendar", &["ics"])
        .set_file_name("wilma-calendar.ics")
        .blocking_save_file()
    else {
        return Ok(false);
    };
    let path = path
        .into_path()
        .map_err(|error| AppError::InvalidCalendarExportPath(error.to_string()))?;
    fs::write(path, calendar)?;
    Ok(true)
}

#[tauri::command]
pub async fn get_notification_settings(
    webview: Webview,
    state: State<'_, AppState>,
) -> Result<NotificationSettingsResponse, AppError> {
    ensure_shell(&webview)?;
    let store = state.store.lock().await;
    Ok(notification_settings_response(&store))
}

#[tauri::command]
pub async fn get_update_preferences(
    webview: Webview,
    state: State<'_, AppState>,
) -> Result<UpdatePreferencesResponse, AppError> {
    ensure_shell(&webview)?;
    let store = state.store.lock().await;
    Ok(update_preferences_response(&store))
}

#[tauri::command]
pub async fn set_update_check_on_startup(
    webview: Webview,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<UpdatePreferencesResponse, AppError> {
    ensure_shell(&webview)?;
    let mut store = state.store.lock().await;
    let previous = store.update_preferences.clone();
    store.update_preferences.check_on_startup = enabled;
    if let Err(error) = persist_settings(&state.settings_file, &store) {
        store.update_preferences = previous;
        return Err(error);
    }
    Ok(update_preferences_response(&store))
}

#[tauri::command]
pub async fn set_notification_settings(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    settings: NotificationSettingsInput,
) -> Result<NotificationSettingsResponse, AppError> {
    ensure_shell(&webview)?;
    let quiet_hours_start = parse_quiet_hours_time(&settings.quiet_hours_start)?;
    let quiet_hours_end = parse_quiet_hours_time(&settings.quiet_hours_end)?;
    if settings.quiet_hours_enabled && quiet_hours_start == quiet_hours_end {
        return Err(AppError::InvalidQuietHoursRange);
    }

    let mut store = state.store.lock().await;
    let account_ids: HashSet<_> = store.accounts.iter().map(|account| account.id).collect();
    let mut account_enabled = HashMap::new();
    for (id, enabled) in settings.account_enabled {
        let id = Uuid::parse_str(&id).map_err(|_| AppError::InvalidAccountId)?;
        if !account_ids.contains(&id) {
            return Err(AppError::AccountNotFound);
        }
        account_enabled.insert(id, enabled);
    }

    let autolaunch = app.autolaunch();
    let was_autolaunch_enabled = autolaunch
        .is_enabled()
        .map_err(|error| AppError::Autostart(error.to_string()))?;
    let previous_preferences = store.notification_preferences.clone();
    for id in &account_ids {
        if let Some(enabled) = account_enabled.get(id) {
            store
                .notification_preferences
                .account_enabled
                .insert(*id, *enabled);
        }
    }
    store.notification_preferences.messages_enabled = settings.messages_enabled;
    store.notification_preferences.minimize_to_tray = settings.minimize_to_tray;
    store.notification_preferences.start_with_windows = settings.start_with_windows;
    store.notification_preferences.quiet_hours_enabled = settings.quiet_hours_enabled;
    store.notification_preferences.quiet_hours_start = quiet_hours_start;
    store.notification_preferences.quiet_hours_end = quiet_hours_end;
    store.notification_preferences.paused = settings.paused;
    if was_autolaunch_enabled != settings.start_with_windows {
        let result = if settings.start_with_windows {
            autolaunch.enable()
        } else {
            autolaunch.disable()
        };
        if let Err(error) = result {
            store.notification_preferences = previous_preferences;
            return Err(AppError::Autostart(error.to_string()));
        }
    }
    if let Err(error) = persist_settings(&state.settings_file, &store) {
        store.notification_preferences = previous_preferences;
        if was_autolaunch_enabled != settings.start_with_windows {
            let rollback = if was_autolaunch_enabled {
                autolaunch.enable()
            } else {
                autolaunch.disable()
            };
            if let Err(rollback_error) = rollback {
                return Err(AppError::AutostartRollback(format!(
                    "{error}; {rollback_error}"
                )));
            }
        }
        return Err(error);
    }
    state
        .minimize_to_tray
        .store(settings.minimize_to_tray, Ordering::Relaxed);
    let response = notification_settings_response(&store);
    drop(store);

    refresh_tray(&app, &state).await?;
    emit_notification_settings_updated(&app);
    Ok(response)
}

#[tauri::command]
pub async fn clear_cached_messages(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    id: String,
) -> Result<ClearMessageCacheResponse, AppError> {
    ensure_shell(&webview)?;
    let id = Uuid::parse_str(&id).map_err(|_| AppError::InvalidAccountId)?;
    let store = state.store.lock().await;
    let account = store
        .accounts
        .iter()
        .find(|account| account.id == id)
        .ok_or(AppError::AccountNotFound)?;
    let account_label = account.label.clone();
    drop(store);
    let cache_dir = state.message_cache_dir.clone();
    let cleared = tauri::async_runtime::spawn_blocking(move || {
        crate::message_cache::clear_cached_messages(&cache_dir, id)
    })
    .await
    .map_err(|error| AppError::MessageCacheTaskFailed(error.to_string()))??;
    if let Err(error) = refresh_tray(&app, &state).await {
        emit_native_status(&app, format!("Could not refresh the system tray: {error}"));
    }

    Ok(ClearMessageCacheResponse {
        account_label,
        cleared,
    })
}

pub(crate) async fn clear_new_message_count(
    app: &AppHandle,
    state: &AppState,
    id: Uuid,
) -> Result<(), AppError> {
    let cache_dir = state.message_cache_dir.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::message_cache::clear_new_since_view_count(&cache_dir, id)
    })
    .await
    .map_err(|error| AppError::MessageCacheTaskFailed(error.to_string()))??;
    state.message_poller.note_success(id, Instant::now()).await;
    refresh_tray(app, state).await
}

#[tauri::command]
pub async fn set_message_polling_online(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    online: bool,
) -> Result<(), AppError> {
    ensure_shell(&webview)?;
    state
        .message_poller
        .set_online(online, Instant::now())
        .await;
    refresh_tray(&app, &state).await
}

#[tauri::command]
pub async fn set_language(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    language: Language,
) -> Result<AccountsResponse, AppError> {
    ensure_shell(&webview)?;
    let mut store = state.store.lock().await;
    let previous_language = store.language;
    if language != previous_language {
        store.language = language;
        if let Err(error) = persist_settings(&state.settings_file, &store) {
            store.language = previous_language;
            if let Err(restore_error) = persist_settings(&state.settings_file, &store) {
                return Err(AppError::SettingsRollbackFailed(format!(
                    "{error}; {restore_error}"
                )));
            }
            return Err(error);
        }
    }
    let response = accounts_response(&store);
    drop(store);
    if let Err(error) = refresh_tray(&app, &state).await {
        emit_native_status(&app, format!("Could not refresh the system tray: {error}"));
    }
    Ok(response)
}

#[tauri::command]
pub async fn acknowledge_notice(
    webview: Webview,
    state: State<'_, AppState>,
) -> Result<AccountsResponse, AppError> {
    ensure_shell(&webview)?;
    let mut store = state.store.lock().await;
    let previously_acknowledged = store.notice_acknowledged;
    store.notice_acknowledged = true;
    if let Err(error) = persist_settings(&state.settings_file, &store) {
        store.notice_acknowledged = previously_acknowledged;
        return Err(error);
    }
    Ok(accounts_response(&store))
}

#[tauri::command]
pub async fn add_account(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    label: String,
    url: String,
) -> Result<Account, AppError> {
    ensure_shell(&webview)?;
    let label = validate_label(&label)?;
    let url = validate_directory_wilma_url(&url)?.to_string();
    let mut store = state.store.lock().await;

    let account = Account {
        id: Uuid::new_v4(),
        label,
        url,
    };
    let previous_accounts = store.accounts.clone();
    let previous_active_id = store.active_id;
    let mut updated_accounts = previous_accounts.clone();
    updated_accounts.push(account.clone());
    persist_accounts(&state.accounts_file, &updated_accounts)?;
    store.accounts = updated_accounts;
    store.active_id = Some(account.id);
    if let Err(error) = persist_settings(&state.settings_file, &store) {
        store.accounts = previous_accounts.clone();
        store.active_id = previous_active_id;
        let rollback = persist_accounts(&state.accounts_file, &previous_accounts)
            .and_then(|()| persist_settings(&state.settings_file, &store));
        return match rollback {
            Ok(()) => Err(error),
            Err(rollback_error) => Err(AppError::AddRollbackFailed(format!(
                "{error}; {rollback_error}"
            ))),
        };
    }
    drop(store);
    if let Err(error) = refresh_tray(&app, &state).await {
        emit_native_status(&app, format!("Could not refresh the system tray: {error}"));
    }

    Ok(account)
}

#[tauri::command]
pub async fn select_account(
    webview: Webview,
    state: State<'_, AppState>,
    id: String,
) -> Result<AccountsResponse, AppError> {
    ensure_shell(&webview)?;
    let id = Uuid::parse_str(&id).map_err(|_| AppError::InvalidAccountId)?;
    let mut store = state.store.lock().await;
    select_account_locked(&state, &mut store, id)
}

#[tauri::command]
pub async fn remove_account(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    id: String,
) -> Result<AccountsResponse, AppError> {
    ensure_shell(&webview)?;
    let id = Uuid::parse_str(&id).map_err(|_| AppError::InvalidAccountId)?;
    let mut store = state.store.lock().await;
    let index = store
        .accounts
        .iter()
        .position(|account| account.id == id)
        .ok_or(AppError::AccountNotFound)?;
    let was_active = store.active_id == Some(id);
    crate::native::forget_account(&app, id).await?;
    state.message_poller.remove_account(id).await;
    crate::message_cache::remove_account_cache(&state.message_cache_dir, id)?;

    let mut updated_accounts = store.accounts.clone();
    updated_accounts.remove(index);
    persist_accounts(&state.accounts_file, &updated_accounts)?;

    store.accounts = updated_accounts;
    if was_active {
        store.active_id = store.accounts.first().map(|account| account.id);
    }
    store.notification_preferences.account_enabled.remove(&id);
    store.appearance.remove(&id);
    store.appearance_libraries.remove(&id);
    persist_settings(&state.settings_file, &store)?;
    crate::appearance::remove_account_assets(&app.path().app_local_data_dir()?, id)?;

    let response = AccountsResponse {
        accounts: store.accounts.clone(),
        active_id: store.active_id,
        language: store.language,
        notice_acknowledged: store.notice_acknowledged,
    };
    drop(store);
    if let Err(error) = refresh_tray(&app, &state).await {
        emit_native_status(&app, format!("Could not refresh the system tray: {error}"));
    }
    if let Err(error) = app.emit_to(
        EventTarget::webview("shell"),
        "account-changed",
        response.clone(),
    ) {
        eprintln!("Account removal succeeded but the shell update failed: {error}");
    }
    emit_notification_settings_updated(&app);
    Ok(response)
}

fn accounts_response(store: &AccountStore) -> AccountsResponse {
    AccountsResponse {
        accounts: store.accounts.clone(),
        active_id: store.active_id,
        language: store.language,
        notice_acknowledged: store.notice_acknowledged,
    }
}

fn select_account_locked(
    state: &AppState,
    store: &mut AccountStore,
    id: Uuid,
) -> Result<AccountsResponse, AppError> {
    let account = store
        .accounts
        .iter()
        .find(|account| account.id == id)
        .cloned()
        .ok_or(AppError::AccountNotFound)?;
    validate_directory_wilma_url(&account.url)?;
    let previous_active_id = store.active_id;
    store.active_id = Some(id);
    if let Err(error) = persist_settings(&state.settings_file, store) {
        store.active_id = previous_active_id;
        return Err(error);
    }

    Ok(accounts_response(store))
}

pub(crate) fn ensure_shell(webview: &Webview) -> Result<(), AppError> {
    if webview.label() == "shell" {
        Ok(())
    } else {
        Err(AppError::UnauthorizedWebview)
    }
}

fn load_accounts(path: &Path) -> Result<Vec<Account>, AppError> {
    let contents = match fs::read(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };

    let accounts: Vec<Account> = serde_json::from_slice(&contents)?;
    let mut ids = HashSet::with_capacity(accounts.len());
    for account in &accounts {
        if validate_label(&account.label).is_err()
            || validate_wilma_url(&account.url).is_err()
            || !ids.insert(account.id)
        {
            return Err(AppError::InvalidAccountStore);
        }
    }
    Ok(accounts)
}

fn load_settings(path: &Path, accounts: &[Account]) -> Result<PersistedSettings, AppError> {
    let contents = match fs::read(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(PersistedSettings::default());
        }
        Err(error) => return Err(error.into()),
    };
    let mut settings: PersistedSettings =
        serde_json::from_slice(&contents).map_err(|_| AppError::InvalidSettings)?;
    let preferences = &settings.notification_preferences;
    if preferences.quiet_hours_start >= 24 * 60
        || preferences.quiet_hours_end >= 24 * 60
        || (preferences.quiet_hours_enabled
            && preferences.quiet_hours_start == preferences.quiet_hours_end)
    {
        return Err(AppError::InvalidSettings);
    }

    let account_ids: HashSet<_> = accounts.iter().map(|account| account.id).collect();
    if !settings
        .active_id
        .map(|id| account_ids.contains(&id))
        .unwrap_or(false)
    {
        settings.active_id = None;
    }
    settings
        .notification_preferences
        .account_enabled
        .retain(|id, _| account_ids.contains(id));
    Ok(settings)
}

fn persist_settings(path: &Path, store: &AccountStore) -> Result<(), AppError> {
    let settings = PersistedSettings {
        active_id: store.active_id,
        language: store.language,
        notice_acknowledged: store.notice_acknowledged,
        notification_preferences: store.notification_preferences.clone(),
        update_preferences: store.update_preferences.clone(),
        appearance: store.appearance.clone(),
        appearance_libraries: store.appearance_libraries.clone(),
    };
    fs::write(path, serde_json::to_vec_pretty(&settings)?)?;
    Ok(())
}

fn prune_unremembered_accounts(
    accounts: &mut Vec<Account>,
    mut has_credentials: impl FnMut(Uuid) -> Result<bool, AppError>,
) -> Result<Vec<Uuid>, AppError> {
    let mut unremembered_ids = Vec::new();
    for account in accounts.iter() {
        if !has_credentials(account.id)? {
            unremembered_ids.push(account.id);
        }
    }
    let unremembered_set = unremembered_ids.iter().copied().collect::<HashSet<_>>();
    accounts.retain(|account| !unremembered_set.contains(&account.id));
    Ok(unremembered_ids)
}

fn persist_accounts(path: &Path, accounts: &[Account]) -> Result<(), AppError> {
    let contents = serde_json::to_vec_pretty(accounts)?;
    fs::write(path, contents)?;
    Ok(())
}

fn validate_label(label: &str) -> Result<String, AppError> {
    let label = label.trim();
    if label.is_empty()
        || label.chars().count() > MAX_ACCOUNT_LABEL_CHARS
        || label.chars().any(char::is_control)
    {
        return Err(AppError::InvalidAccountLabel);
    }
    Ok(label.to_owned())
}

fn validate_wilma_url(value: &str) -> Result<Url, AppError> {
    let url = Url::parse(value).map_err(|_| AppError::InvalidWilmaUrl)?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(AppError::InvalidWilmaUrl);
    }
    Ok(url)
}

fn validate_directory_wilma_url(value: &str) -> Result<Url, AppError> {
    let url = validate_wilma_url(value)?;
    let origin = url.origin().ascii_serialization();
    if !school_directory_origins()?.contains(&origin) {
        return Err(AppError::UnsupportedWilmaSchool);
    }
    Ok(url)
}

fn is_listed_wilma_url(value: &str) -> Result<bool, AppError> {
    let url = validate_wilma_url(value)?;
    let origin = url.origin().ascii_serialization();
    Ok(school_directory_origins()?.contains(&origin))
}

fn school_directory_origins() -> Result<&'static HashSet<String>, AppError> {
    static ORIGINS: OnceLock<Result<HashSet<String>, String>> = OnceLock::new();
    match ORIGINS.get_or_init(|| {
        let entries: Vec<WilmaDirectoryEntry> =
            serde_json::from_str(include_str!("../../src/wilma-schools.json"))
                .map_err(|error| error.to_string())?;
        let mut origins = HashSet::with_capacity(entries.len());
        for entry in entries {
            validate_label(&entry.name).map_err(|error| error.to_string())?;
            let url = validate_wilma_url(&entry.url).map_err(|error| error.to_string())?;
            let host = url
                .host_str()
                .ok_or_else(|| "A directory URL does not include a hostname.".to_owned())?;
            if url.path() != "/" || !host.ends_with(".inschool.fi") {
                return Err(format!("Unsupported directory URL: {}", entry.url));
            }
            if !origins.insert(url.origin().ascii_serialization()) {
                return Err(format!("Duplicate directory URL: {}", entry.url));
            }
        }
        if origins.is_empty() {
            return Err("The directory contains no schools.".to_owned());
        }
        Ok(origins)
    }) {
        Ok(origins) => Ok(origins),
        Err(error) => Err(AppError::InvalidSchoolDirectory(error.clone())),
    }
}

fn start_message_poll_scheduler(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            let state = app.state::<AppState>();
            if let Err(error) = dispatch_due_message_poll(&app, &state).await {
                emit_native_status(&app, format!("Native message polling failed: {error}"));
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    });
}

async fn dispatch_due_message_poll(app: &AppHandle, state: &AppState) -> Result<(), AppError> {
    let (accounts, notice_acknowledged) = {
        let store = state.store.lock().await;
        (store.accounts.clone(), store.notice_acknowledged)
    };
    if !notice_acknowledged {
        return Ok(());
    }
    let native_state = app.state::<crate::native::NativeState>();
    let active_sessions: HashSet<_> = crate::native::active_session_ids(&native_state)
        .await
        .into_iter()
        .collect();
    for account in &accounts {
        match crate::native::restore_remembered_session(&native_state, account.id, &account.url)
            .await
        {
            Ok(true) if !active_sessions.contains(&account.id) => {
                app.emit_to(
                    EventTarget::webview("shell"),
                    "native-session-restored",
                    account.id.to_string(),
                )?;
            }
            Ok(_) | Err(crate::native::NativeError::CredentialsMissing) => {}
            Err(error) => {
                emit_native_status(
                    app,
                    format!("Could not restore a saved Wilma session: {error}"),
                );
            }
        }
    }

    let account_ids = crate::native::active_session_ids(&native_state).await;
    if let Some((account_id, retry_after)) =
        state.message_poller.expire_timed_out(Instant::now()).await
    {
        if let Some(account) = accounts.iter().find(|account| account.id == account_id) {
            emit_message_poll_failure(app, account.label.clone(), retry_after);
        }
    }

    let Some(request) = state
        .message_poller
        .claim_due(&account_ids, Instant::now())
        .await
    else {
        return Ok(());
    };
    let Some(account) = accounts
        .iter()
        .find(|account| account.id == request.account_id)
    else {
        return Ok(());
    };
    let result = crate::native::poll_message_list(&native_state, request.account_id).await;
    let outcome = match result {
        Ok(messages) => {
            cache_native_message_list(app, state, account, messages).await?;
            crate::message_polling::PollOutcome::Success
        }
        Err(crate::native::NativeError::Wilma(wilma_core::WilmaError::SessionConflict)) => {
            if let Err(error) =
                show_session_expired_notification(app, account, state.store.lock().await.language)
            {
                emit_native_status(
                    app,
                    format!("Could not show the sign-in notification: {error}"),
                );
            }
            crate::message_polling::PollOutcome::SessionExpired
        }
        Err(error) => {
            emit_message_poll_failure(app, account.label.clone(), Duration::from_secs(300));
            emit_native_status(
                app,
                format!("Message sync failed for {}: {error}", account.label),
            );
            crate::message_polling::PollOutcome::Error
        }
    };
    state
        .message_poller
        .complete(request.account_id, request.poll_id, outcome, Instant::now())
        .await;
    refresh_tray(app, state).await?;
    Ok(())
}

async fn cache_native_message_list(
    app: &AppHandle,
    state: &AppState,
    account: &Account,
    messages: wilma_core::MessageList,
) -> Result<(), AppError> {
    let skipped_invalid_items = messages.skipped_invalid_items;
    let body = serde_json::json!({
        "Messages": messages.messages.iter().map(|message| {
            serde_json::json!({
                "Id": message.id,
                "Subject": message.subject,
                "Sender": message.sender,
                "TimeStamp": message.timestamp.map(|timestamp| timestamp.format("%Y-%m-%d %H:%M").to_string()),
            })
        }).collect::<Vec<_>>()
    })
    .to_string();
    let cache_dir = state.message_cache_dir.clone();
    let account_id = account.id;
    let mut summary = tauri::async_runtime::spawn_blocking(move || {
        crate::message_cache::upsert_message_list(&cache_dir, account_id, &body)
    })
    .await
    .map_err(|error| AppError::MessageCacheTaskFailed(error.to_string()))??;
    summary.skipped = summary.skipped.saturating_add(skipped_invalid_items);
    summary.received = summary.received.saturating_add(skipped_invalid_items);

    let (preferences, language) = {
        let store = state.store.lock().await;
        (store.notification_preferences.clone(), store.language)
    };
    if summary.new_messages > 0 && !summary.baseline {
        match should_send_message_notification(&preferences, account.id) {
            Ok(true) => {
                if let Err(error) =
                    show_message_notification(app, account, summary.new_messages, language)
                {
                    emit_native_status(
                        app,
                        format!("Could not show a new-message notification: {error}"),
                    );
                }
            }
            Ok(false) => {}
            Err(error) => emit_native_status(app, error.to_string()),
        }
    }
    if let Err(error) = app.emit_to(
        EventTarget::webview("shell"),
        "message-cache-updated",
        MessageCacheUpdate {
            account_label: account.label.clone(),
            received: summary.received,
            stored: summary.stored,
            total_cached: summary.total_cached,
            skipped: summary.skipped,
            invalid_optional_fields: summary.invalid_optional_fields,
            new_messages: summary.new_messages,
            baseline: summary.baseline,
        },
    ) {
        eprintln!("Native message-cache update could not reach the shell: {error}");
    }
    refresh_tray(app, state).await?;
    Ok(())
}

fn emit_message_poll_failure(app: &AppHandle, account_label: String, retry_after: Duration) {
    let payload = MessagePollFailure {
        account_label,
        retry_seconds: retry_after.as_secs(),
    };
    if let Err(error) = app.emit_to(
        EventTarget::webview("shell"),
        "message-poll-failed",
        payload,
    ) {
        eprintln!("Message poll failure status could not reach shell: {error}");
    }
}

fn notification_settings_response(store: &AccountStore) -> NotificationSettingsResponse {
    let preferences = &store.notification_preferences;
    NotificationSettingsResponse {
        messages_enabled: preferences.messages_enabled,
        minimize_to_tray: preferences.minimize_to_tray,
        start_with_windows: preferences.start_with_windows,
        quiet_hours_enabled: preferences.quiet_hours_enabled,
        quiet_hours_start: format_quiet_hours_time(preferences.quiet_hours_start),
        quiet_hours_end: format_quiet_hours_time(preferences.quiet_hours_end),
        paused: preferences.paused,
        accounts: store
            .accounts
            .iter()
            .map(|account| NotificationAccountSetting {
                id: account.id,
                label: account.label.clone(),
                enabled: preferences
                    .account_enabled
                    .get(&account.id)
                    .copied()
                    .unwrap_or(true),
            })
            .collect(),
    }
}

fn update_preferences_response(store: &AccountStore) -> UpdatePreferencesResponse {
    UpdatePreferencesResponse {
        check_on_startup: store.update_preferences.check_on_startup,
    }
}

fn parse_quiet_hours_time(value: &str) -> Result<u16, AppError> {
    let bytes = value.as_bytes();
    if bytes.len() != 5
        || bytes[2] != b':'
        || !bytes[..2].iter().all(u8::is_ascii_digit)
        || !bytes[3..].iter().all(u8::is_ascii_digit)
    {
        return Err(AppError::InvalidQuietHoursTime);
    }
    let hour = value[..2]
        .parse::<u16>()
        .map_err(|_| AppError::InvalidQuietHoursTime)?;
    let minute = value[3..]
        .parse::<u16>()
        .map_err(|_| AppError::InvalidQuietHoursTime)?;
    if hour > 23 || minute > 59 {
        return Err(AppError::InvalidQuietHoursTime);
    }
    Ok(hour * 60 + minute)
}

fn format_quiet_hours_time(minutes: u16) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

fn quiet_hours_active(now: u16, enabled: bool, start: u16, end: u16) -> bool {
    if !enabled || start == end {
        return false;
    }
    if start < end {
        (start..end).contains(&now)
    } else {
        now >= start || now < end
    }
}

fn should_send_message_notification(
    preferences: &NotificationPreferences,
    account_id: Uuid,
) -> Result<bool, AppError> {
    if !preferences.messages_enabled
        || preferences.paused
        || !preferences
            .account_enabled
            .get(&account_id)
            .copied()
            .unwrap_or(true)
    {
        return Ok(false);
    }
    if !preferences.quiet_hours_enabled {
        return Ok(true);
    }
    let local_time = OffsetDateTime::now_local()
        .map_err(|error| AppError::LocalTimeUnavailable(error.to_string()))?;
    let now = u16::from(local_time.hour()) * 60 + u16::from(local_time.minute());
    Ok(!quiet_hours_active(
        now,
        preferences.quiet_hours_enabled,
        preferences.quiet_hours_start,
        preferences.quiet_hours_end,
    ))
}

fn show_message_notification(
    app: &AppHandle,
    account: &Account,
    new_messages: usize,
    language: Language,
) -> Result<(), AppError> {
    let (title, body) = match language {
        Language::En => {
            let message_count = if new_messages == 1 {
                "new message"
            } else {
                "new messages"
            };
            (
                "New Wilma messages",
                format!("{}: {} {message_count}", account.label, new_messages),
            )
        }
        Language::Fi => {
            let message_count = if new_messages == 1 {
                "uusi viesti"
            } else {
                "uutta viestiä"
            };
            (
                "Uusia Wilma-viestejä",
                format!("{}: {} {message_count}", account.label, new_messages),
            )
        }
        Language::Sv => {
            let message_count = if new_messages == 1 {
                "nytt meddelande"
            } else {
                "nya meddelanden"
            };
            (
                "Nya Wilma-meddelanden",
                format!("{}: {} {message_count}", account.label, new_messages),
            )
        }
    };
    app.notification()
        .builder()
        .title(title)
        .body(body)
        .extra("accountId", account.id.to_string())
        .show()
        .map_err(|error| AppError::Notification(error.to_string()))
}

fn show_session_expired_notification(
    app: &AppHandle,
    account: &Account,
    language: Language,
) -> Result<(), AppError> {
    let (title, body) = match language {
        Language::En => (
            "Wilma sign-in expired",
            format!(
                "{}: Sign in again to resume message updates.",
                account.label
            ),
        ),
        Language::Fi => (
            "Wilma-kirjautuminen vanhentui",
            format!(
                "{}: Kirjaudu uudelleen jatkaaksesi viestien päivitystä.",
                account.label
            ),
        ),
        Language::Sv => (
            "Wilma-inloggningen har upphört",
            format!(
                "{}: Logga in igen för att återuppta uppdateringen av meddelanden.",
                account.label
            ),
        ),
    };
    app.notification()
        .builder()
        .title(title)
        .body(body)
        .extra("accountId", account.id.to_string())
        .show()
        .map_err(|error| AppError::Notification(error.to_string()))
}

fn register_notification_action_handler(app: AppHandle) -> Result<(), AppError> {
    let callback_app = app.clone();
    app.notification()
        .on_action(move |event| {
            if event.action_id() != "tap" {
                return;
            }
            let account_id = event
                .notification()
                .and_then(|notification| notification.extra().get("accountId"))
                .and_then(serde_json::Value::as_str)
                .and_then(|id| Uuid::parse_str(id).ok());
            let Some(account_id) = account_id else {
                return;
            };
            let app = callback_app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(error) = open_account_messages(&app, account_id).await {
                    emit_native_status(
                        &app,
                        format!("Could not open the account's Messages page: {error}"),
                    );
                }
            });
        })
        .map_err(|error| AppError::Notification(error.to_string()))
}

async fn open_account_messages(app: &AppHandle, id: Uuid) -> Result<(), AppError> {
    let window = app
        .get_window("main")
        .ok_or(AppError::MainWindowUnavailable)?;
    let state = app.state::<AppState>();
    let response = {
        let mut store = state.store.lock().await;
        select_account_locked(&state, &mut store, id)?
    };
    window.show()?;
    window.set_focus()?;
    app.emit_to(EventTarget::webview("shell"), "account-changed", response)?;
    app.emit_to(
        EventTarget::webview("shell"),
        "open-native-view",
        "messages",
    )?;
    Ok(())
}

pub(crate) fn show_main_window(app: &AppHandle) {
    let result = app
        .get_window("main")
        .ok_or(AppError::MainWindowUnavailable)
        .and_then(|window| {
            window.show()?;
            window.set_focus()?;
            Ok(())
        });
    if let Err(error) = result {
        emit_native_status(app, format!("Could not show the main window: {error}"));
    }
}

async fn select_account_from_tray(
    app: &AppHandle,
    state: &AppState,
    id: Uuid,
) -> Result<(), AppError> {
    let window = app
        .get_window("main")
        .ok_or(AppError::MainWindowUnavailable)?;
    let response = {
        let mut store = state.store.lock().await;
        select_account_locked(state, &mut store, id)?
    };
    window.show()?;
    window.set_focus()?;
    if let Err(error) = app.emit_to(EventTarget::webview("shell"), "account-changed", response) {
        eprintln!("Tray account selection succeeded but the shell update failed: {error}");
    }
    Ok(())
}

async fn toggle_tray_preference(
    app: &AppHandle,
    state: &AppState,
    preference: &str,
) -> Result<(), AppError> {
    let mut store = state.store.lock().await;
    let previous_preferences = store.notification_preferences.clone();
    match preference {
        "tray-pause-notifications" => {
            store.notification_preferences.paused = !store.notification_preferences.paused;
        }
        "tray-minimize-to-tray" => {
            store.notification_preferences.minimize_to_tray =
                !store.notification_preferences.minimize_to_tray;
        }
        _ => return Ok(()),
    }
    if let Err(error) = persist_settings(&state.settings_file, &store) {
        store.notification_preferences = previous_preferences;
        return Err(error);
    }
    state.minimize_to_tray.store(
        store.notification_preferences.minimize_to_tray,
        Ordering::Relaxed,
    );
    drop(store);
    refresh_tray(app, state).await?;
    emit_notification_settings_updated(app);
    Ok(())
}

async fn refresh_tray(app: &AppHandle, state: &AppState) -> Result<(), AppError> {
    let (accounts, active_id, language) = {
        let store = state.store.lock().await;
        (store.accounts.clone(), store.active_id, store.language)
    };
    let account_ids = accounts
        .iter()
        .map(|account| account.id)
        .collect::<Vec<_>>();
    let cache_dir = state.message_cache_dir.clone();
    let cached_account_ids = account_ids.clone();
    let counts = tauri::async_runtime::spawn_blocking(move || {
        cached_account_ids
            .iter()
            .map(|account_id| {
                crate::message_cache::read_new_since_view_count(&cache_dir, *account_id)
                    .map(|count| (*account_id, count))
            })
            .collect::<Result<HashMap<_, _>, _>>()
    })
    .await
    .map_err(|error| AppError::MessageCacheTaskFailed(error.to_string()))??;
    let total_new = counts.values().copied().fold(0_u64, u64::saturating_add);
    let today = Local::now().date_naive();
    refresh_tray_quick_look(app, state, active_id, today).await;
    let icon = badged_tray_image(total_new);
    let tooltip = match language {
        Language::En => format!("Wilma Desktop — {total_new} new since viewing Messages"),
        Language::Fi => {
            format!("Wilma Desktop — {total_new} uutta viestiä listan katselun jälkeen")
        }
        Language::Sv => {
            let new_messages = if total_new == 1 {
                "nytt meddelande"
            } else {
                "nya meddelanden"
            };
            format!("Wilma Desktop — {total_new} {new_messages} sedan du visade Meddelanden")
        }
    };
    let tray_guard = state
        .tray_icon
        .lock()
        .map_err(|_| AppError::TrayStateUnavailable)?;
    if let Some(tray) = tray_guard.as_ref() {
        tray.set_icon(Some(icon))?;
        tray.set_tooltip(Some(tooltip))?;
    }
    Ok(())
}

async fn refresh_tray_quick_look(
    app: &AppHandle,
    state: &AppState,
    account_id: Option<Uuid>,
    today: NaiveDate,
) -> Option<TrayQuickLook> {
    let Some(account_id) = account_id else {
        *state.tray_quick_look.lock().await = TrayQuickLookCache::default();
        return None;
    };

    let native_state = app.state::<crate::native::NativeState>();
    let session_active = crate::native::active_session_ids(&native_state)
        .await
        .contains(&account_id);
    let mut cache = state.tray_quick_look.lock().await;
    let stale = cache.account_id != Some(account_id)
        || cache.date != Some(today)
        || (cache.awaiting_session && session_active)
        || cache.refreshed_at.is_none_or(|refreshed_at| {
            refreshed_at.elapsed() >= cache.retry_after.unwrap_or(Duration::from_secs(300))
        });
    if !stale {
        return cache.snapshot.clone();
    }

    cache.account_id = Some(account_id);
    cache.date = Some(today);
    cache.refreshed_at = Some(Instant::now());
    cache.snapshot = None;
    match crate::native::tray_quick_look(&native_state, account_id, today).await {
        Ok((schedule_result, unread_result)) => {
            let lessons = schedule_result.map(|schedule| {
                let mut lessons: Vec<TrayQuickLookLesson> = schedule
                    .lessons
                    .into_iter()
                    .filter(|lesson| lesson.date == today)
                    .map(|lesson| TrayQuickLookLesson {
                        start: lesson.start,
                        end: lesson.end,
                        subject: match lesson.subject().as_str() {
                            "" => "Lesson".to_owned(),
                            subject => subject.to_owned(),
                        },
                        rooms: lesson.rooms().into_iter().map(str::to_owned).collect(),
                    })
                    .collect();
                lessons.sort_by_key(|lesson| lesson.start);
                lessons
            });
            let unread_count = unread_result;
            if let Err(error) = &lessons {
                emit_native_status(app, format!("Could not refresh tray timetable: {error}"));
            }
            if let Err(error) = &unread_count {
                emit_native_status(app, format!("Could not refresh tray unread count: {error}"));
            }
            cache.awaiting_session = false;
            cache.retry_after = Some(if lessons.is_err() && unread_count.is_err() {
                Duration::from_secs(60)
            } else {
                Duration::from_secs(300)
            });
            cache.snapshot = Some(TrayQuickLook {
                lessons: lessons.ok(),
                unread_count: unread_count.ok(),
            });
        }
        Err(error) => {
            cache.awaiting_session =
                matches!(&error, crate::native::NativeError::CredentialsMissing);
            if cache.awaiting_session {
                cache.retry_after = Some(Duration::from_secs(60));
            } else {
                cache.retry_after = Some(Duration::from_secs(300));
                emit_native_status(app, format!("Could not refresh tray quick-look: {error}"));
            }
        }
    }
    cache.snapshot.clone()
}

pub(crate) fn refresh_tray_after_session_change(app: &AppHandle, account_id: Uuid) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        {
            let mut cache = state.tray_quick_look.lock().await;
            if cache.account_id == Some(account_id) {
                cache.refreshed_at = None;
                cache.awaiting_session = false;
            }
        }
        if let Err(error) = refresh_tray(&app, &state).await {
            emit_native_status(
                &app,
                format!("Could not refresh tray quick-look after sign-in: {error}"),
            );
        }
    });
}

fn ensure_tray_popup(webview: &Webview) -> Result<(), AppError> {
    if webview.label() == TRAY_POPUP_LABEL {
        Ok(())
    } else {
        Err(AppError::UnauthorizedWebview)
    }
}

fn toggle_tray_popup(app: &AppHandle, tray_position: PhysicalPosition<f64>) {
    let main_thread_app = app.clone();
    let status_app = app.clone();
    if let Err(error) = app.run_on_main_thread(move || {
        let result = (|| {
            let popup = main_thread_app
                .get_webview_window(TRAY_POPUP_LABEL)
                .ok_or(AppError::TrayPopupUnavailable)?;
            if popup.is_visible()? {
                popup.hide()?;
            } else {
                show_tray_popup_window(&main_thread_app, &popup, tray_position)?;
            }
            Ok::<(), AppError>(())
        })();
        if let Err(error) = result {
            emit_native_status(
                &main_thread_app,
                format!("Could not toggle the tray quick-look: {error}"),
            );
        }
    }) {
        emit_native_status(
            &status_app,
            format!("Could not schedule the tray quick-look: {error}"),
        );
    }
}

fn show_tray_popup(app: &AppHandle, tray_position: PhysicalPosition<f64>) {
    let main_thread_app = app.clone();
    let status_app = app.clone();
    if let Err(error) = app.run_on_main_thread(move || {
        let result = (|| {
            let popup = main_thread_app
                .get_webview_window(TRAY_POPUP_LABEL)
                .ok_or(AppError::TrayPopupUnavailable)?;
            show_tray_popup_window(&main_thread_app, &popup, tray_position)
        })();
        if let Err(error) = result {
            emit_native_status(
                &main_thread_app,
                format!("Could not show the tray quick-look: {error}"),
            );
        }
    }) {
        emit_native_status(
            &status_app,
            format!("Could not schedule the tray quick-look: {error}"),
        );
    }
}

fn show_tray_popup_window(
    app: &AppHandle,
    popup: &WebviewWindow,
    tray_position: PhysicalPosition<f64>,
) -> Result<(), AppError> {
    popup.set_position(tray_popup_position(app, popup, tray_position)?)?;
    popup.show()?;
    popup.set_focus()?;
    Ok(())
}

fn tray_popup_position(
    app: &AppHandle,
    popup: &WebviewWindow,
    tray_position: PhysicalPosition<f64>,
) -> Result<PhysicalPosition<i32>, AppError> {
    let size = popup.outer_size()?;
    let width = size.width.min(i32::MAX as u32) as i32;
    let height = size.height.min(i32::MAX as u32) as i32;
    let monitor = app
        .monitor_from_point(tray_position.x, tray_position.y)?
        .or(app.primary_monitor()?);
    let Some(monitor) = monitor else {
        return Ok(PhysicalPosition::new(
            (tray_position.x.round() as i32).saturating_sub(width),
            (tray_position.y.round() as i32).saturating_sub(height),
        ));
    };
    let work_area = monitor.work_area();
    let left = work_area.position.x;
    let top = work_area.position.y;
    let right = left.saturating_add(work_area.size.width.min(i32::MAX as u32) as i32);
    let bottom = top.saturating_add(work_area.size.height.min(i32::MAX as u32) as i32);
    let scale_factor = monitor.scale_factor();
    let padding = (12.0 * scale_factor).round() as i32;
    let desired_x = (tray_position.x.round() as i32)
        .saturating_sub(width)
        .saturating_add((24.0 * scale_factor).round() as i32);
    let desired_y = (tray_position.y.round() as i32)
        .saturating_sub(height)
        .saturating_sub(padding);
    let max_x = right.saturating_sub(width).max(left);
    let max_y = bottom.saturating_sub(height).max(top);
    Ok(PhysicalPosition::new(
        desired_x.max(left).min(max_x),
        desired_y.max(top).min(max_y),
    ))
}

fn hide_tray_popup(app: &AppHandle) -> Result<(), AppError> {
    app.get_webview_window(TRAY_POPUP_LABEL)
        .ok_or(AppError::TrayPopupUnavailable)?
        .hide()?;
    Ok(())
}

#[cfg(test)]
fn countdown_label(start: NaiveTime, now: NaiveTime, language: Language) -> String {
    let seconds = (start - now).num_seconds().max(0);
    let minutes = (seconds + 59) / 60;
    let hours = minutes / 60;
    let remaining_minutes = minutes % 60;
    let duration = if hours > 0 {
        format!("{hours}h {remaining_minutes}m")
    } else {
        format!("{minutes}m")
    };
    match language {
        Language::En => format!("in {duration}"),
        Language::Fi => format!("{duration} kuluttua"),
        Language::Sv => format!("om {duration}"),
    }
}

fn start_tray_refresh_scheduler(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            let state = app.state::<AppState>();
            if let Err(error) = refresh_tray(&app, &state).await {
                emit_native_status(
                    &app,
                    format!("Could not refresh the tray quick-look: {error}"),
                );
            }
        }
    });
}

fn badged_tray_image(count: u64) -> Image<'static> {
    let width = 32_usize;
    let height = 32_usize;
    let mut rgba = vec![0_u8; width * height * 4];
    draw_circle(&mut rgba, width, height, 16, 16, 15, [18, 60, 98, 255]);
    draw_line(
        &mut rgba,
        width,
        height,
        (7, 9),
        (11, 23),
        [255, 255, 255, 255],
    );
    draw_line(
        &mut rgba,
        width,
        height,
        (11, 23),
        (16, 14),
        [255, 255, 255, 255],
    );
    draw_line(
        &mut rgba,
        width,
        height,
        (16, 14),
        (21, 23),
        [255, 255, 255, 255],
    );
    draw_line(
        &mut rgba,
        width,
        height,
        (21, 23),
        (25, 9),
        [255, 255, 255, 255],
    );
    if count > 0 {
        let diameter = 16;
        let radius = diameter / 2;
        let center_x = width - radius - 1;
        let center_y = radius + 1;
        draw_circle(
            &mut rgba,
            width,
            height,
            center_x,
            center_y,
            radius + 1,
            [255, 255, 255, 255],
        );
        draw_circle(
            &mut rgba,
            width,
            height,
            center_x,
            center_y,
            radius,
            [203, 38, 48, 255],
        );
        draw_badge_text(
            &mut rgba, width, height, center_x, center_y, count, diameter,
        );
    }
    Image::new_owned(rgba, width as u32, height as u32)
}

fn draw_line(
    rgba: &mut [u8],
    width: usize,
    height: usize,
    start: (isize, isize),
    end: (isize, isize),
    color: [u8; 4],
) {
    let dx = (end.0 - start.0).abs();
    let dy = -(end.1 - start.1).abs();
    let step_x = if start.0 < end.0 { 1 } else { -1 };
    let step_y = if start.1 < end.1 { 1 } else { -1 };
    let mut error = dx + dy;
    let (mut x, mut y) = start;
    loop {
        for offset_y in -1..=1 {
            for offset_x in -1..=1 {
                let pixel_x = x + offset_x;
                let pixel_y = y + offset_y;
                if pixel_x >= 0
                    && pixel_y >= 0
                    && pixel_x < width as isize
                    && pixel_y < height as isize
                {
                    let pixel = (pixel_y as usize * width + pixel_x as usize) * 4;
                    rgba[pixel..pixel + 4].copy_from_slice(&color);
                }
            }
        }
        if (x, y) == end {
            break;
        }
        let twice_error = 2 * error;
        if twice_error >= dy {
            error += dy;
            x += step_x;
        }
        if twice_error <= dx {
            error += dx;
            y += step_y;
        }
    }
}

fn draw_circle(
    rgba: &mut [u8],
    width: usize,
    height: usize,
    center_x: usize,
    center_y: usize,
    radius: usize,
    color: [u8; 4],
) {
    let radius_squared = (radius * radius) as isize;
    let start_x = center_x.saturating_sub(radius);
    let end_x = (center_x + radius).min(width.saturating_sub(1));
    let start_y = center_y.saturating_sub(radius);
    let end_y = (center_y + radius).min(height.saturating_sub(1));
    for y in start_y..=end_y {
        for x in start_x..=end_x {
            let dx = x as isize - center_x as isize;
            let dy = y as isize - center_y as isize;
            if dx * dx + dy * dy <= radius_squared {
                let pixel = (y * width + x) * 4;
                rgba[pixel..pixel + 4].copy_from_slice(&color);
            }
        }
    }
}

fn draw_badge_text(
    rgba: &mut [u8],
    width: usize,
    height: usize,
    center_x: usize,
    center_y: usize,
    count: u64,
    diameter: usize,
) {
    let text = if count > 99 {
        "99+".to_owned()
    } else {
        count.to_string()
    };
    let character_count = text.chars().count();
    let text_width_units = character_count * 3 + character_count.saturating_sub(1);
    let available = diameter.saturating_sub(4);
    let scale = (available / text_width_units).min(available / 5).max(1);
    let glyph_width = 3 * scale;
    let spacing = scale;
    let text_width =
        text.chars().count() * glyph_width + text.chars().count().saturating_sub(1) * spacing;
    let text_height = 5 * scale;
    let start_x = center_x.saturating_sub(text_width / 2);
    let start_y = center_y.saturating_sub(text_height / 2);
    for (index, character) in text.chars().enumerate() {
        let glyph = match character {
            '0' => [0b111, 0b101, 0b101, 0b101, 0b111],
            '1' => [0b010, 0b110, 0b010, 0b010, 0b111],
            '2' => [0b111, 0b001, 0b111, 0b100, 0b111],
            '3' => [0b111, 0b001, 0b111, 0b001, 0b111],
            '4' => [0b101, 0b101, 0b111, 0b001, 0b001],
            '5' => [0b111, 0b100, 0b111, 0b001, 0b111],
            '6' => [0b111, 0b100, 0b111, 0b101, 0b111],
            '7' => [0b111, 0b001, 0b010, 0b010, 0b010],
            '8' => [0b111, 0b101, 0b111, 0b101, 0b111],
            '9' => [0b111, 0b101, 0b111, 0b001, 0b111],
            '+' => [0b000, 0b010, 0b111, 0b010, 0b000],
            _ => continue,
        };
        let glyph_x = start_x + index * (glyph_width + spacing);
        for (row, bits) in glyph.iter().enumerate() {
            for column in 0..3 {
                if bits & (1 << (2 - column)) == 0 {
                    continue;
                }
                for dy in 0..scale {
                    for dx in 0..scale {
                        let x = glyph_x + column * scale + dx;
                        let y = start_y + row * scale + dy;
                        if x < width && y < height {
                            let pixel = (y * width + x) * 4;
                            rgba[pixel..pixel + 4].copy_from_slice(&[255, 255, 255, 255]);
                        }
                    }
                }
            }
        }
    }
}

fn emit_notification_settings_updated(app: &AppHandle) {
    if let Err(error) = app.emit_to(
        EventTarget::webview("shell"),
        "notification-settings-updated",
        (),
    ) {
        eprintln!("Notification settings changed but the shell could not be updated: {error}");
    }
}

fn emit_native_status(app: &AppHandle, message: String) {
    if let Err(error) = app.emit_to(
        EventTarget::webview("shell"),
        "native-status",
        message.clone(),
    ) {
        eprintln!("Native status could not reach the shell: {message}; {error}");
    }
}

#[cfg(test)]
mod native_ui_tests {
    use super::{
        badged_tray_image, countdown_label, load_settings, persist_settings,
        prune_unremembered_accounts, Account, AccountStore, Language, NotificationPreferences,
        UpdatePreferences,
    };
    use crate::appearance::{AppearanceLibrary, AppearanceSettings};
    use chrono::NaiveTime;
    use std::{
        collections::{HashMap, HashSet},
        fs,
    };
    use uuid::Uuid;

    #[test]
    fn tray_icon_uses_wilma_colors_and_unread_badge() {
        let icon = badged_tray_image(0);
        assert_eq!((icon.width(), icon.height()), (32, 32));
        let pixels = icon.rgba();
        let background = (5 * 32 + 16) * 4;
        assert_eq!(&pixels[background..background + 4], &[18, 60, 98, 255]);
        assert!(pixels
            .chunks_exact(4)
            .any(|pixel| pixel == [255, 255, 255, 255]));

        let badged = badged_tray_image(4);
        assert!(badged
            .rgba()
            .chunks_exact(4)
            .any(|pixel| pixel == [203, 38, 48, 255]));
    }

    #[test]
    fn tray_countdown_rounds_up_and_localizes() {
        let now = NaiveTime::from_hms_opt(9, 0, 0).expect("valid time");
        let next = NaiveTime::from_hms_opt(10, 5, 0).expect("valid time");
        assert_eq!(countdown_label(next, now, Language::En), "in 1h 5m");
        assert_eq!(countdown_label(next, now, Language::Fi), "1h 5m kuluttua");
        assert_eq!(
            countdown_label(
                NaiveTime::from_hms_opt(9, 0, 59).expect("valid time"),
                now,
                Language::En
            ),
            "in 1m"
        );
    }

    #[test]
    fn autostart_is_disabled_by_default_and_for_existing_settings() {
        assert!(!NotificationPreferences::default().start_with_windows);

        let preferences: NotificationPreferences = serde_json::from_str(
            r#"{"messagesEnabled":true,"accountEnabled":{},"quietHoursEnabled":false,"quietHoursStart":1320,"quietHoursEnd":420,"minimizeToTray":true,"paused":false}"#,
        )
        .expect("deserialize settings saved before the autostart option existed");
        assert!(!preferences.start_with_windows);
    }

    #[test]
    fn swedish_language_code_round_trips() {
        let serialized = serde_json::to_string(&Language::Sv).expect("serialize Swedish language");
        assert_eq!(serialized, "\"sv\"");

        let language: Language =
            serde_json::from_str(&serialized).expect("deserialize Swedish language");
        assert_eq!(language, Language::Sv);
    }

    #[test]
    fn settings_round_trip_active_account_without_webview_state() {
        let directory = std::env::temp_dir().join(format!("wilma-settings-{}", Uuid::new_v4()));
        fs::create_dir_all(&directory).expect("create settings directory");
        let path = directory.join("settings.json");
        let id = Uuid::new_v4();
        let account = Account {
            id,
            label: "School".to_owned(),
            url: "https://school.inschool.fi".to_owned(),
        };
        let appearance = AppearanceSettings {
            theme: "dark".to_owned(),
            ..Default::default()
        };
        let appearance_library = AppearanceLibrary::from_existing(Some(appearance.clone()));
        let store = AccountStore {
            accounts: vec![account.clone()],
            active_id: Some(id),
            language: Language::Fi,
            notice_acknowledged: true,
            notification_preferences: NotificationPreferences {
                account_enabled: HashMap::from([(id, false)]),
                ..Default::default()
            },
            update_preferences: UpdatePreferences {
                check_on_startup: false,
            },
            appearance: HashMap::from([(id, appearance)]),
            appearance_libraries: HashMap::from([(id, appearance_library.clone())]),
        };

        persist_settings(&path, &store).expect("save settings");
        let settings = load_settings(&path, &[account]).expect("load settings");

        assert_eq!(settings.active_id, Some(id));
        assert_eq!(settings.language, Language::Fi);
        assert!(settings.notice_acknowledged);
        assert!(!settings.update_preferences.check_on_startup);
        assert_eq!(
            settings.notification_preferences.account_enabled.get(&id),
            Some(&false)
        );
        assert_eq!(
            settings
                .appearance
                .get(&id)
                .map(|value| value.theme.as_str()),
            Some("dark")
        );
        assert_eq!(
            settings.appearance_libraries.get(&id),
            Some(&appearance_library)
        );
        fs::remove_dir_all(directory).expect("remove settings directory");
    }

    #[test]
    fn accounts_without_saved_credentials_are_removed_on_restart() {
        let remembered = Account {
            id: Uuid::new_v4(),
            label: "Remembered".to_owned(),
            url: "https://remembered.inschool.fi".to_owned(),
        };
        let temporary = Account {
            id: Uuid::new_v4(),
            label: "Temporary".to_owned(),
            url: "https://temporary.inschool.fi".to_owned(),
        };
        let mut accounts = vec![remembered.clone(), temporary.clone()];
        let remembered_ids = HashSet::from([remembered.id]);

        let removed_ids =
            prune_unremembered_accounts(&mut accounts, |id| Ok(remembered_ids.contains(&id)))
                .expect("prune unremembered accounts");

        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].id, remembered.id);
        assert_eq!(removed_ids, vec![temporary.id]);
    }

    #[test]
    fn missing_update_preferences_default_to_startup_checks_enabled() {
        let settings: super::PersistedSettings =
            serde_json::from_str("{}").expect("deserialize legacy settings");

        assert!(settings.update_preferences.check_on_startup);
    }
}
