use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Mutex as StdMutex, OnceLock,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use tauri::{
    async_runtime::Mutex,
    image::Image,
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, EventTarget, LogicalPosition, LogicalSize, Manager, State, Webview,
    WebviewBuilder, WebviewUrl, Window, WindowEvent,
};
use tauri_plugin_notification::NotificationExt;
use thiserror::Error;
use time::OffsetDateTime;
use url::Url;
use uuid::Uuid;

const SIDEBAR_WIDTH_RATIO: f64 = 0.225;
const INITIAL_WINDOW_WIDTH: f64 = 1200.0;
const INITIAL_WINDOW_HEIGHT: f64 = 800.0;
const ACCOUNT_VIEW_PREFIX: &str = "wilma-";
const DEFAULT_ZOOM: f64 = 1.0;
const MIN_ZOOM: f64 = 0.5;
const MAX_ZOOM: f64 = 2.0;
const MAX_ACCOUNT_LABEL_CHARS: usize = 120;
const MAX_DEBUG_CAPTURE_BYTES: usize = 2 * 1024 * 1024;
const MAX_DEBUG_CAPTURE_FILES_PER_RUN: usize = 100;
const DEBUG_CAPTURE_DIRECTORY: &str = "wilma-debug-captures";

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
    #[error("This command is only available to the desktop shell.")]
    UnauthorizedWebview,
    #[error("The account's Wilma webview could not be found.")]
    AccountWebviewNotFound,
    #[error("There are no accounts to select.")]
    NoAccounts,
    #[error("Could not finish saving the account because cleanup also failed: {0}")]
    AddRollbackFailed(String),
    #[error("Could not restore the previous zoom after saving settings failed: {0}")]
    ZoomRollbackFailed(String),
    #[error("Could not restore the previous language settings: {0}")]
    SettingsRollbackFailed(String),
    #[error("Debug capture is available only in development builds.")]
    DebugCaptureUnavailable,
    #[error("Debug capture is disabled.")]
    DebugCaptureDisabled,
    #[error("The response is not an eligible Wilma list JSON GET response.")]
    InvalidDebugCapture,
    #[error("The JSON response is larger than the 2 MiB capture limit.")]
    DebugCaptureTooLarge,
    #[error("The response contains a credential-like field and was not saved.")]
    DebugCaptureContainsCredentials,
    #[error("The debug capture limit for this app run has been reached.")]
    DebugCaptureLimitReached,
    #[error("Could not save debug capture: {0}")]
    DebugCaptureTaskFailed(String),
    #[error("Could not update capture mode in an account webview: {0}")]
    DebugCaptureUpdateFailed(String),
    #[error("The captured response is not valid JSON.")]
    InvalidDebugCaptureJson,
    #[error("The observed request metadata is invalid.")]
    InvalidDebugCaptureObservation,
    #[error("Only successful GET /messages/list responses may enter the message cache.")]
    InvalidMessageListResponse,
    #[error("The message poll request is invalid or no longer active.")]
    InvalidMessagePollRequest,
    #[error(transparent)]
    MessageCache(#[from] crate::message_cache::MessageCacheError),
    #[error("The message-cache task could not complete: {0}")]
    MessageCacheTaskFailed(String),
    #[error("The notification plugin could not be initialized: {0}")]
    Notification(String),
    #[error("The application icon could not be loaded for the system tray.")]
    MissingTrayIcon,
    #[error("The local tray icon state is unavailable.")]
    TrayStateUnavailable,
    #[error("The message-list view state is unavailable.")]
    MessageViewStateUnavailable,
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
}

#[derive(Default)]
struct AccountStore {
    accounts: Vec<Account>,
    active_id: Option<Uuid>,
    zoom_levels: HashMap<Uuid, f64>,
    language: Language,
    notice_acknowledged: bool,
    debug_capture_enabled: bool,
    notification_preferences: NotificationPreferences,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct PersistedSettings {
    active_id: Option<Uuid>,
    zoom_levels: HashMap<Uuid, f64>,
    language: Language,
    notice_acknowledged: bool,
    debug_capture_enabled: bool,
    notification_preferences: NotificationPreferences,
}

pub struct AppState {
    store: Mutex<AccountStore>,
    accounts_file: PathBuf,
    settings_file: PathBuf,
    profiles_dir: PathBuf,
    message_cache_dir: PathBuf,
    debug_capture_count: AtomicUsize,
    message_poller: crate::message_polling::MessagePoller,
    minimize_to_tray: AtomicBool,
    tray_icon: StdMutex<Option<TrayIcon>>,
    messages_view_active: StdMutex<HashSet<Uuid>>,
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
            paused: false,
        }
    }
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationSettingsInput {
    messages_enabled: bool,
    minimize_to_tray: bool,
    quiet_hours_enabled: bool,
    quiet_hours_start: String,
    quiet_hours_end: String,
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
    quiet_hours_enabled: bool,
    quiet_hours_start: String,
    quiet_hours_end: String,
    paused: bool,
    accounts: Vec<NotificationAccountSetting>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugCaptureSettings {
    available: bool,
    enabled: bool,
    directory: Option<String>,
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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DebugCaptureMetadata {
    account_id: Uuid,
    captured_at_unix_ms: u128,
    request_path: String,
    status: u16,
    content_type: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DebugCaptureObservation {
    method: String,
    path: String,
    status: u16,
    content_type: String,
}

pub fn setup(app: &mut tauri::App) -> Result<(), AppError> {
    let app_data_dir = app.path().app_local_data_dir()?;
    let profiles_dir = app_data_dir.join("account-webviews");
    let message_cache_dir = app_data_dir.join("wilma-cache").join("messages");
    let accounts_file = app_data_dir.join("accounts.json");
    let settings_file = app_data_dir.join("settings.json");
    fs::create_dir_all(&profiles_dir)?;

    let accounts = load_accounts(&accounts_file)?;
    let mut settings = load_settings(&settings_file, &accounts)?;
    let active_is_supported = if let Some(active_id) = settings.active_id {
        if let Some(account) = accounts.iter().find(|account| account.id == active_id) {
            is_listed_wilma_url(&account.url)?
        } else {
            false
        }
    } else {
        false
    };
    if !active_is_supported {
        settings.active_id = first_supported_account(&accounts)?;
    }
    let store = AccountStore {
        accounts: accounts.clone(),
        active_id: settings.active_id,
        zoom_levels: settings.zoom_levels,
        language: settings.language,
        notice_acknowledged: settings.notice_acknowledged,
        debug_capture_enabled: cfg!(debug_assertions) && settings.debug_capture_enabled,
        notification_preferences: settings.notification_preferences,
    };
    let active_id = store.active_id;
    let zoom_levels = store.zoom_levels.clone();
    let language = store.language;
    let notification_preferences = store.notification_preferences.clone();
    let minimize_to_tray = notification_preferences.minimize_to_tray;
    persist_settings(&settings_file, &store)?;
    if !app.manage(AppState {
        store: Mutex::new(store),
        accounts_file,
        settings_file,
        profiles_dir: profiles_dir.clone(),
        message_cache_dir,
        debug_capture_count: AtomicUsize::new(0),
        message_poller: crate::message_polling::MessagePoller::default(),
        minimize_to_tray: AtomicBool::new(minimize_to_tray),
        tray_icon: StdMutex::new(None),
        messages_view_active: StdMutex::new(HashSet::new()),
    }) {
        return Err(AppError::InvalidAccountStore);
    }
    register_notification_action_handler(app.handle().clone())?;

    let window = Window::builder(app, "main")
        .title("Wilma Desktop")
        .inner_size(INITIAL_WINDOW_WIDTH, INITIAL_WINDOW_HEIGHT)
        .min_inner_size(800.0, 600.0)
        .menu(crate::build_menu(app.handle(), language)?)
        .on_menu_event(|window, event| {
            super::dispatch_menu_event(window, event.id().as_ref().to_owned());
        })
        .build()?;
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
                if let Err(error) = close_window.hide() {
                    emit_native_status(
                        &close_app,
                        format!("Could not minimize the window to the tray: {error}"),
                    );
                }
            }
        }
    });

    let shell = WebviewBuilder::new("shell", WebviewUrl::App("index.html".into())).auto_resize();
    let window_size = logical_inner_size(&window)?;
    window.add_child(shell, LogicalPosition::new(0.0, 0.0), window_size)?;

    for account in &accounts {
        if !is_listed_wilma_url(&account.url)? {
            continue;
        }
        let view = create_account_webview(&window, &profiles_dir, account)?;
        let zoom = zoom_levels
            .get(&account.id)
            .copied()
            .unwrap_or(DEFAULT_ZOOM);
        view.set_zoom(zoom)?;
    }

    if let Some(active_id) = active_id {
        activate_account_webview(&window, active_id)?;
    }

    let tray_menu = build_tray_menu(
        app.handle(),
        language,
        &accounts,
        &notification_preferences,
        &HashMap::new(),
        &HashSet::new(),
        true,
    )?;
    let tray_icon = TrayIconBuilder::with_id("wilma-tray")
        .icon(badged_tray_image(app.handle(), 0)?)
        .tooltip("Wilma Desktop")
        .menu(&tray_menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            handle_tray_menu_event(app, event.id().as_ref().to_owned());
        })
        .on_tray_icon_event(|tray, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                }
            ) {
                show_main_window(tray.app_handle());
            }
        })
        .build(app)?;
    {
        let state = app.state::<AppState>();
        *state
            .tray_icon
            .lock()
            .map_err(|_| AppError::TrayStateUnavailable)? = Some(tray_icon);
    }

    start_message_poll_scheduler(app.handle().clone(), window.clone());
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
pub async fn get_notification_settings(
    webview: Webview,
    state: State<'_, AppState>,
) -> Result<NotificationSettingsResponse, AppError> {
    ensure_shell(&webview)?;
    let store = state.store.lock().await;
    Ok(notification_settings_response(&store))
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
    store.notification_preferences.quiet_hours_enabled = settings.quiet_hours_enabled;
    store.notification_preferences.quiet_hours_start = quiet_hours_start;
    store.notification_preferences.quiet_hours_end = quiet_hours_end;
    if let Err(error) = persist_settings(&state.settings_file, &store) {
        store.notification_preferences = previous_preferences;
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
pub async fn get_debug_capture_settings(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
) -> Result<DebugCaptureSettings, AppError> {
    ensure_shell(&webview)?;
    let store = state.store.lock().await;
    debug_capture_settings(&app, store.debug_capture_enabled)
}

#[tauri::command]
pub async fn set_debug_capture_enabled(
    app: AppHandle,
    webview: Webview,
    window: Window,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<DebugCaptureSettings, AppError> {
    ensure_shell(&webview)?;
    if !cfg!(debug_assertions) {
        return Err(AppError::DebugCaptureUnavailable);
    }

    let mut store = state.store.lock().await;
    let previous_enabled = store.debug_capture_enabled;
    if enabled {
        fs::create_dir_all(debug_capture_directory(&app)?)?;
    }
    store.debug_capture_enabled = enabled;
    if let Err(error) = persist_settings(&state.settings_file, &store) {
        store.debug_capture_enabled = previous_enabled;
        return Err(error);
    }
    drop(store);

    let script = format!("window.__WILMA_DESKTOP_SET_CAPTURE_ENABLED__?.({enabled});");
    let mut failed_labels = Vec::new();
    for account_view in window
        .webviews()
        .into_iter()
        .filter(|view| view.label().starts_with(ACCOUNT_VIEW_PREFIX))
    {
        if let Err(error) = account_view.eval(&script) {
            failed_labels.push(format!("{}: {error}", account_view.label()));
        }
    }
    if !failed_labels.is_empty() {
        return Err(AppError::DebugCaptureUpdateFailed(failed_labels.join("; ")));
    }

    debug_capture_settings(&app, enabled)
}

#[tauri::command]
pub async fn get_debug_capture_enabled(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
) -> Result<bool, AppError> {
    if webview.label() == "shell" {
        return Ok(false);
    }
    let store = state.store.lock().await;
    match account_for_webview(&webview, &store) {
        Ok(account) if cfg!(debug_assertions) && store.debug_capture_enabled => {
            if let Err(error) = app.emit_to(
                EventTarget::webview("shell"),
                "debug-capture-bridge-ready",
                account.label.clone(),
            ) {
                eprintln!("Capture bridge is active but shell status update failed: {error}");
            }
            Ok(true)
        }
        Ok(_) => Ok(false),
        Err(AppError::UnauthorizedWebview) => Ok(false),
        Err(error) => Err(error),
    }
}

#[tauri::command]
pub async fn report_debug_capture_observation(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    path: String,
    method: String,
    status: u16,
    content_type: String,
) -> Result<(), AppError> {
    if !cfg!(debug_assertions) {
        return Ok(());
    }
    let store = state.store.lock().await;
    if !store.debug_capture_enabled {
        return Ok(());
    }
    account_for_webview(&webview, &store)?;
    let method = method.to_ascii_uppercase();
    let is_document = method == "DOCUMENT" && status == 0;
    let is_http_response = matches!(
        method.as_str(),
        "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "OPTIONS" | "HEAD"
    ) && (100..600).contains(&status);
    if !path.starts_with('/')
        || path.len() > 2048
        || path.contains('?')
        || path.contains('#')
        || path.chars().any(char::is_control)
        || content_type.len() > 128
        || content_type.chars().any(char::is_control)
        || !(is_document || is_http_response)
    {
        return Err(AppError::InvalidDebugCaptureObservation);
    }
    let sanitized_path = path
        .split('/')
        .map(|segment| {
            let is_numeric = !segment.is_empty() && segment.chars().all(|c| c.is_ascii_digit());
            if is_numeric || Uuid::parse_str(segment).is_ok() {
                "{id}"
            } else {
                segment
            }
        })
        .collect::<Vec<_>>()
        .join("/");
    if let Err(error) = app.emit_to(
        EventTarget::webview("shell"),
        "debug-capture-observed",
        DebugCaptureObservation {
            method,
            path: sanitized_path,
            status,
            content_type,
        },
    ) {
        eprintln!("Could not report observed Wilma JSON metadata: {error}");
    }
    Ok(())
}

#[tauri::command]
pub async fn capture_index_json(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    request_url: String,
    method: String,
    content_type: String,
    status: u16,
    body: String,
) -> Result<(), AppError> {
    if !cfg!(debug_assertions) {
        return Err(AppError::DebugCaptureUnavailable);
    }
    let store = state.store.lock().await;
    if !store.debug_capture_enabled {
        return Err(AppError::DebugCaptureDisabled);
    }
    let account = account_for_webview(&webview, &store)?.clone();
    if let Err(error) = validate_debug_capture(&request_url, &account.url, &method, status, &body) {
        if let Err(emit_error) = app.emit_to(
            EventTarget::webview("shell"),
            "debug-capture-skipped",
            error.to_string(),
        ) {
            eprintln!("Debug capture was skipped but shell status update failed: {emit_error}");
        }
        return Err(error);
    }
    let capture_index = loop {
        let current = state.debug_capture_count.load(Ordering::Relaxed);
        if current >= MAX_DEBUG_CAPTURE_FILES_PER_RUN {
            return Err(AppError::DebugCaptureLimitReached);
        }
        if state
            .debug_capture_count
            .compare_exchange_weak(current, current + 1, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
        {
            break current + 1;
        }
    };
    drop(store);

    let url = Url::parse(&request_url).map_err(|_| AppError::InvalidDebugCapture)?;
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| AppError::InvalidDebugCapture)?
        .as_millis();
    let metadata = DebugCaptureMetadata {
        account_id: account.id,
        captured_at_unix_ms: timestamp,
        request_path: url.path().to_owned(),
        status,
        content_type,
    };
    let directory = debug_capture_directory(&app)?.join(account.id.to_string());
    tauri::async_runtime::spawn_blocking(move || -> Result<(), AppError> {
        fs::create_dir_all(&directory)?;
        let filename = format!("wilma-json-{timestamp}-{capture_index:03}");
        let body_path = directory.join(format!("{filename}.json"));
        let metadata_path = directory.join(format!("{filename}.meta.json"));
        fs::write(body_path, body)?;
        fs::write(metadata_path, serde_json::to_vec_pretty(&metadata)?)?;
        Ok(())
    })
    .await
    .map_err(|error| AppError::DebugCaptureTaskFailed(error.to_string()))??;
    if let Err(error) = app.emit_to(
        EventTarget::webview("shell"),
        "debug-capture-saved",
        account.label,
    ) {
        eprintln!("Capture saved but shell status update failed: {error}");
    }
    Ok(())
}

#[tauri::command]
pub async fn cache_wilma_message_list(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    path: String,
    method: String,
    status: u16,
    body: String,
) -> Result<(), AppError> {
    if path != "/messages/list"
        || !method.eq_ignore_ascii_case("GET")
        || !(200..300).contains(&status)
    {
        return Err(AppError::InvalidMessageListResponse);
    }

    let account = {
        let store = state.store.lock().await;
        account_for_webview(&webview, &store)?.clone()
    };
    let cache_dir = state.message_cache_dir.clone();
    let account_id = account.id;
    let cache_result = tauri::async_runtime::spawn_blocking(move || {
        crate::message_cache::upsert_message_list(&cache_dir, account_id, &body)
    })
    .await
    .map_err(|error| AppError::MessageCacheTaskFailed(error.to_string()))?;
    let mut summary = match cache_result {
        Ok(summary) => summary,
        Err(error) => {
            let message = error.to_string();
            if let Err(emit_error) = app.emit_to(
                EventTarget::webview("shell"),
                "message-cache-warning",
                message.clone(),
            ) {
                eprintln!("Message cache warning could not reach shell: {message}; {emit_error}");
            }
            return Err(error.into());
        }
    };

    let messages_view_active = state
        .messages_view_active
        .lock()
        .map_err(|_| AppError::MessageViewStateUnavailable)?
        .contains(&account_id);
    if messages_view_active {
        let cache_dir = state.message_cache_dir.clone();
        match tauri::async_runtime::spawn_blocking(move || {
            crate::message_cache::clear_new_since_view_count(&cache_dir, account_id)
        })
        .await
        .map_err(|error| AppError::MessageCacheTaskFailed(error.to_string()))?
        {
            Ok(_) => summary.new_since_view = 0,
            Err(error) => emit_native_status(
                &app,
                format!("Could not clear the viewed-message badge: {error}"),
            ),
        }
    }

    state
        .message_poller
        .note_success(account_id, Instant::now())
        .await;
    let (preferences, language) = {
        let store = state.store.lock().await;
        (store.notification_preferences.clone(), store.language)
    };
    if summary.new_messages > 0 && !summary.baseline {
        match should_send_message_notification(&preferences, account_id) {
            Ok(true) => {
                if let Err(error) =
                    show_message_notification(&app, &account, summary.new_messages, language)
                {
                    emit_native_status(
                        &app,
                        format!("Could not show a new-message notification: {error}"),
                    );
                }
            }
            Ok(false) => {}
            Err(error) => emit_native_status(&app, error.to_string()),
        }
    }

    if let Err(error) = refresh_tray(&app, &state).await {
        emit_native_status(&app, format!("Could not refresh the system tray: {error}"));
    }
    if let Err(error) = app.emit_to(
        EventTarget::webview("shell"),
        "message-cache-updated",
        MessageCacheUpdate {
            account_label: account.label,
            received: summary.received,
            stored: summary.stored,
            total_cached: summary.total_cached,
            skipped: summary.skipped,
            invalid_optional_fields: summary.invalid_optional_fields,
            new_messages: summary.new_messages,
            baseline: summary.baseline,
        },
    ) {
        eprintln!("Message-cache update could not reach shell: {error}");
    }
    if summary.skipped > 0 || summary.invalid_optional_fields > 0 {
        let warning = format!(
            "Wilma message-list schema warning: skipped {} of {} entries and found {} optional fields with unexpected types.",
            summary.skipped, summary.received, summary.invalid_optional_fields
        );
        if let Err(error) = app.emit_to(
            EventTarget::webview("shell"),
            "message-cache-warning",
            warning.clone(),
        ) {
            eprintln!("Message-cache warning could not reach shell: {warning}; {error}");
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn report_messages_view_state(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    active: bool,
) -> Result<(), AppError> {
    let account_id = {
        let store = state.store.lock().await;
        account_for_webview(&webview, &store)?.id
    };
    if active {
        state
            .messages_view_active
            .lock()
            .map_err(|_| AppError::MessageViewStateUnavailable)?
            .insert(account_id);
        let cache_dir = state.message_cache_dir.clone();
        tauri::async_runtime::spawn_blocking(move || {
            crate::message_cache::clear_new_since_view_count(&cache_dir, account_id)
        })
        .await
        .map_err(|error| AppError::MessageCacheTaskFailed(error.to_string()))??;
    } else {
        state
            .messages_view_active
            .lock()
            .map_err(|_| AppError::MessageViewStateUnavailable)?
            .remove(&account_id);
    }
    if active {
        if let Err(error) = refresh_tray(&app, &state).await {
            emit_native_status(&app, format!("Could not refresh the system tray: {error}"));
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn report_message_poll_result(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    poll_id: String,
    outcome: crate::message_polling::PollOutcome,
) -> Result<(), AppError> {
    let poll_id = Uuid::parse_str(&poll_id).map_err(|_| AppError::InvalidMessagePollRequest)?;
    let (account, language) = {
        let store = state.store.lock().await;
        (
            account_for_webview(&webview, &store)?.clone(),
            store.language,
        )
    };
    let completion = state
        .message_poller
        .complete(account.id, poll_id, outcome, Instant::now())
        .await
        .ok_or(AppError::InvalidMessagePollRequest)?;

    match completion {
        crate::message_polling::PollCompletion::Success
        | crate::message_polling::PollCompletion::Offline => {}
        crate::message_polling::PollCompletion::Error { retry_after } => {
            emit_message_poll_failure(&app, account.label, retry_after);
        }
        crate::message_polling::PollCompletion::SessionExpired => {
            if let Err(error) = app.emit_to(
                EventTarget::webview("shell"),
                "message-session-expired",
                account.label.clone(),
            ) {
                eprintln!("Session-expired status could not reach shell: {error}");
            }
            if let Err(error) = show_session_expired_notification(&app, &account, language) {
                emit_native_status(
                    &app,
                    format!("Could not show the sign-in notification: {error}"),
                );
            }
        }
    }

    if let Err(error) = refresh_tray(&app, &state).await {
        emit_native_status(&app, format!("Could not refresh the system tray: {error}"));
    }
    Ok(())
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
    if let Err(error) = refresh_tray(&app, &state).await {
        emit_native_status(&app, format!("Could not refresh the system tray: {error}"));
    }
    Ok(())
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

#[tauri::command]
pub async fn set_language(
    app: AppHandle,
    webview: Webview,
    window: Window,
    state: State<'_, AppState>,
    language: Language,
) -> Result<AccountsResponse, AppError> {
    ensure_shell(&webview)?;
    let mut store = state.store.lock().await;
    let previous_language = store.language;
    if language != previous_language {
        window.set_menu(crate::build_menu(&app, language)?)?;
        store.language = language;
        if let Err(error) = persist_settings(&state.settings_file, &store) {
            store.language = previous_language;
            let restore_settings = persist_settings(&state.settings_file, &store);
            let restore_menu = crate::build_menu(&app, previous_language)
                .map_err(AppError::from)
                .and_then(|menu| window.set_menu(menu).map(|_| ()).map_err(AppError::from));
            if let Err(restore_error) = restore_settings.and(restore_menu) {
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
    window: Window,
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
    let view = match create_account_webview(&window, &state.profiles_dir, &account) {
        Ok(view) => view,
        Err(error) => {
            return match remove_account_profile(&app, &state.profiles_dir, account.id).await {
                Ok(()) => Err(error),
                Err(cleanup_error) => Err(AppError::AddRollbackFailed(format!(
                    "{error}; {cleanup_error}"
                ))),
            };
        }
    };

    let mut updated_accounts = store.accounts.clone();
    updated_accounts.push(account.clone());
    if let Err(save_error) = persist_accounts(&state.accounts_file, &updated_accounts) {
        let cleanup_result =
            close_and_remove_profile(&app, &view, &state.profiles_dir, account.id).await;
        return match cleanup_result {
            Ok(()) => Err(save_error),
            Err(cleanup_error) => Err(AppError::AddRollbackFailed(format!(
                "{save_error}; {cleanup_error}"
            ))),
        };
    }

    store.accounts = updated_accounts;
    if let Err(error) = activate_account_webview(&window, account.id) {
        return Err(error);
    }
    store.active_id = Some(account.id);
    persist_settings(&state.settings_file, &store)?;
    drop(store);
    if let Err(error) = refresh_tray(&app, &state).await {
        emit_native_status(&app, format!("Could not refresh the system tray: {error}"));
    }

    Ok(account)
}

#[tauri::command]
pub async fn select_account(
    webview: Webview,
    window: Window,
    state: State<'_, AppState>,
    id: String,
) -> Result<AccountsResponse, AppError> {
    ensure_shell(&webview)?;
    let id = Uuid::parse_str(&id).map_err(|_| AppError::InvalidAccountId)?;
    let mut store = state.store.lock().await;
    select_account_locked(&window, &state, &mut store, id)
}

#[tauri::command]
pub async fn remove_account(
    app: AppHandle,
    webview: Webview,
    window: Window,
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
    if let Some(view) = find_account_webview(&window, id) {
        view.close()?;
    }
    state.message_poller.remove_account(id).await;
    remove_account_profile(&app, &state.profiles_dir, id).await?;
    remove_profile_directory(debug_capture_directory(&app)?.join(id.to_string())).await?;
    crate::message_cache::remove_account_cache(&state.message_cache_dir, id)?;
    state
        .messages_view_active
        .lock()
        .map_err(|_| AppError::MessageViewStateUnavailable)?
        .remove(&id);

    let mut updated_accounts = store.accounts.clone();
    updated_accounts.remove(index);
    persist_accounts(&state.accounts_file, &updated_accounts)?;

    store.accounts = updated_accounts;
    if was_active {
        store.active_id = first_supported_account(&store.accounts)?;
        if let Some(active_id) = store.active_id {
            activate_account_webview(&window, active_id)?;
        }
    }
    store.zoom_levels.remove(&id);
    store.notification_preferences.account_enabled.remove(&id);
    persist_settings(&state.settings_file, &store)?;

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

pub async fn select_account_at(
    window: &Window,
    state: &AppState,
    index: usize,
) -> Result<AccountsResponse, AppError> {
    let mut store = state.store.lock().await;
    let supported_accounts = supported_account_ids(&store.accounts)?;
    let id = supported_accounts
        .get(index)
        .copied()
        .ok_or(AppError::AccountNotFound)?;
    select_account_locked(window, state, &mut store, id)
}

pub async fn select_next_account(
    window: &Window,
    state: &AppState,
) -> Result<AccountsResponse, AppError> {
    let mut store = state.store.lock().await;
    if store.accounts.is_empty() {
        return Err(AppError::NoAccounts);
    }
    let supported_accounts = supported_account_ids(&store.accounts)?;
    if supported_accounts.is_empty() {
        return Err(AppError::NoAccounts);
    }
    let current_index = store
        .active_id
        .and_then(|active_id| supported_accounts.iter().position(|id| *id == active_id))
        .unwrap_or(supported_accounts.len() - 1);
    let next_index = (current_index + 1) % supported_accounts.len();
    let id = supported_accounts[next_index];
    select_account_locked(window, state, &mut store, id)
}

pub async fn adjust_active_zoom(
    window: &Window,
    state: &AppState,
    adjustment: ZoomAdjustment,
) -> Result<(), AppError> {
    let mut store = state.store.lock().await;
    let id = store.active_id.ok_or(AppError::NoAccounts)?;
    let view = find_account_webview(window, id).ok_or(AppError::AccountWebviewNotFound)?;
    let current_zoom = store.zoom_levels.get(&id).copied().unwrap_or(DEFAULT_ZOOM);
    let next_zoom = match adjustment {
        ZoomAdjustment::In => calculate_zoom(current_zoom, 1),
        ZoomAdjustment::Out => calculate_zoom(current_zoom, -1),
        ZoomAdjustment::Reset => DEFAULT_ZOOM,
    };
    view.set_zoom(next_zoom)?;
    store.zoom_levels.insert(id, next_zoom);
    if let Err(error) = persist_settings(&state.settings_file, &store) {
        store.zoom_levels.insert(id, current_zoom);
        return match view.set_zoom(current_zoom) {
            Ok(()) => Err(error),
            Err(rollback_error) => Err(AppError::ZoomRollbackFailed(format!(
                "{error}; {rollback_error}"
            ))),
        };
    }
    Ok(())
}

pub async fn reload_active_account(window: &Window, state: &AppState) -> Result<(), AppError> {
    let store = state.store.lock().await;
    let id = store.active_id.ok_or(AppError::NoAccounts)?;
    find_account_webview(window, id)
        .ok_or(AppError::AccountWebviewNotFound)?
        .reload()?;
    Ok(())
}

#[derive(Clone, Copy)]
pub enum ZoomAdjustment {
    In,
    Out,
    Reset,
}

fn select_account_locked(
    window: &Window,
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
    if !is_listed_wilma_url(&account.url)? {
        return Err(AppError::UnsupportedSavedAccount);
    }

    let view = match find_account_webview(window, id) {
        Some(view) => view,
        None => create_account_webview(window, &state.profiles_dir, &account)?,
    };
    let zoom = store.zoom_levels.get(&id).copied().unwrap_or(DEFAULT_ZOOM);
    view.set_zoom(zoom)?;
    activate_account_webview(window, id)?;
    let previous_active_id = store.active_id;
    store.active_id = Some(id);
    if let Err(error) = persist_settings(&state.settings_file, store) {
        store.active_id = previous_active_id;
        if let Some(previous_id) = previous_active_id {
            activate_account_webview(window, previous_id)?;
        }
        return Err(error);
    }

    Ok(accounts_response(store))
}

fn ensure_shell(webview: &Webview) -> Result<(), AppError> {
    if webview.label() == "shell" {
        Ok(())
    } else {
        Err(AppError::UnauthorizedWebview)
    }
}

fn account_for_webview<'a>(
    webview: &Webview,
    store: &'a AccountStore,
) -> Result<&'a Account, AppError> {
    let id = webview
        .label()
        .strip_prefix(ACCOUNT_VIEW_PREFIX)
        .and_then(|value| Uuid::parse_str(value).ok())
        .ok_or(AppError::UnauthorizedWebview)?;
    let account = store
        .accounts
        .iter()
        .find(|account| account.id == id)
        .ok_or(AppError::UnauthorizedWebview)?;
    let expected_url = validate_directory_wilma_url(&account.url)?;
    let current_url = webview.url()?;
    if current_url.origin() != expected_url.origin() {
        return Err(AppError::UnauthorizedWebview);
    }
    Ok(account)
}

fn debug_capture_directory(app: &AppHandle) -> Result<PathBuf, AppError> {
    Ok(app
        .path()
        .app_local_data_dir()?
        .join(DEBUG_CAPTURE_DIRECTORY))
}

fn debug_capture_settings(
    app: &AppHandle,
    enabled: bool,
) -> Result<DebugCaptureSettings, AppError> {
    let available = cfg!(debug_assertions);
    let directory = if available {
        Some(debug_capture_directory(app)?.to_string_lossy().into_owned())
    } else {
        None
    };
    Ok(DebugCaptureSettings {
        available,
        enabled: available && enabled,
        directory,
    })
}

fn validate_debug_capture(
    request_url: &str,
    account_url: &str,
    method: &str,
    status: u16,
    body: &str,
) -> Result<(), AppError> {
    if body.len() > MAX_DEBUG_CAPTURE_BYTES {
        return Err(AppError::DebugCaptureTooLarge);
    }
    if !method.eq_ignore_ascii_case("GET") || !(200..300).contains(&status) {
        return Err(AppError::InvalidDebugCapture);
    }

    let request_url = Url::parse(request_url).map_err(|_| AppError::InvalidDebugCapture)?;
    let account_url =
        validate_directory_wilma_url(account_url).map_err(|_| AppError::InvalidDebugCapture)?;
    let path_segments: Vec<_> = request_url
        .path_segments()
        .map(|segments| segments.collect())
        .unwrap_or_default();
    let is_known_message_list = request_url.path().eq_ignore_ascii_case("/messages/list");
    let has_token_path = path_segments
        .iter()
        .any(|segment| segment.eq_ignore_ascii_case("token"));
    let has_index_json = request_url
        .path()
        .to_ascii_lowercase()
        .contains("index_json")
        || request_url
            .query()
            .map(|query| query.to_ascii_lowercase().contains("index_json"))
            .unwrap_or(false);
    if request_url.scheme() != "https"
        || !request_url.username().is_empty()
        || request_url.password().is_some()
        || request_url.origin() != account_url.origin()
        || has_token_path
        || (!has_index_json && !is_known_message_list)
    {
        return Err(AppError::InvalidDebugCapture);
    }

    if let Some(message_index) = path_segments.iter().position(|segment| {
        matches!(
            segment.to_ascii_lowercase().as_str(),
            "message" | "messages"
        )
    }) {
        let is_message_list = is_known_message_list
            || message_index + 1 == path_segments.len()
            || (message_index + 2 == path_segments.len()
                && path_segments[message_index + 1]
                    .to_ascii_lowercase()
                    .contains("index_json"));
        if !is_message_list {
            return Err(AppError::InvalidDebugCapture);
        }
    }

    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|_| AppError::InvalidDebugCaptureJson)?;
    if contains_credential_field(&value) {
        return Err(AppError::DebugCaptureContainsCredentials);
    }
    Ok(())
}

fn contains_credential_field(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Object(object) => object.iter().any(|(key, value)| {
            let normalized_key: String = key
                .chars()
                .filter(|character| character.is_ascii_alphanumeric())
                .map(|character| character.to_ascii_lowercase())
                .collect();
            [
                "password",
                "passwd",
                "cookie",
                "authorization",
                "token",
                "secret",
                "session",
                "csrf",
                "jwt",
            ]
            .iter()
            .any(|sensitive| normalized_key.contains(sensitive))
                || contains_credential_field(value)
        }),
        serde_json::Value::Array(values) => values.iter().any(contains_credential_field),
        _ => false,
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
    if settings
        .zoom_levels
        .values()
        .any(|zoom| !zoom.is_finite() || !(MIN_ZOOM..=MAX_ZOOM).contains(zoom))
    {
        return Err(AppError::InvalidSettings);
    }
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
        .zoom_levels
        .retain(|id, _| account_ids.contains(id));
    settings
        .notification_preferences
        .account_enabled
        .retain(|id, _| account_ids.contains(id));
    Ok(settings)
}

fn persist_settings(path: &Path, store: &AccountStore) -> Result<(), AppError> {
    let settings = PersistedSettings {
        active_id: store.active_id,
        zoom_levels: store.zoom_levels.clone(),
        language: store.language,
        notice_acknowledged: store.notice_acknowledged,
        debug_capture_enabled: store.debug_capture_enabled,
        notification_preferences: store.notification_preferences.clone(),
    };
    fs::write(path, serde_json::to_vec_pretty(&settings)?)?;
    Ok(())
}

fn persist_accounts(path: &Path, accounts: &[Account]) -> Result<(), AppError> {
    let contents = serde_json::to_vec_pretty(accounts)?;
    fs::write(path, contents)?;
    Ok(())
}

fn calculate_zoom(current: f64, steps: i32) -> f64 {
    (current + f64::from(steps) * 0.1).clamp(MIN_ZOOM, MAX_ZOOM)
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

fn supported_account_ids(accounts: &[Account]) -> Result<Vec<Uuid>, AppError> {
    accounts
        .iter()
        .filter_map(|account| match is_listed_wilma_url(&account.url) {
            Ok(true) => Some(Ok(account.id)),
            Ok(false) => None,
            Err(error) => Some(Err(error)),
        })
        .collect()
}

fn first_supported_account(accounts: &[Account]) -> Result<Option<Uuid>, AppError> {
    Ok(supported_account_ids(accounts)?.into_iter().next())
}

fn create_account_webview(
    window: &Window,
    profiles_dir: &Path,
    account: &Account,
) -> Result<Webview, AppError> {
    let url = validate_directory_wilma_url(&account.url)?;
    let profile_dir = account_profile_dir(profiles_dir, account.id);
    fs::create_dir_all(&profile_dir)?;

    let webview_label = account_webview_label(account.id);
    let wilma_origin = url.origin().ascii_serialization();
    let mut builder = WebviewBuilder::new(webview_label.clone(), WebviewUrl::External(url))
        .data_directory(profile_dir)
        .auto_resize()
        .focused(false);
    builder = crate::browser::attach_handlers(builder, window, webview_label, wilma_origin);

    #[cfg(target_os = "macos")]
    {
        builder = builder.profile_identifier(*account.id.as_bytes());
    }

    if let Some(script) = crate::injection::initialization_script() {
        builder = builder.initialization_script(script);
    }

    let window_size = logical_inner_size(window)?;
    let (position, size) = account_webview_bounds(window_size);
    let view = window.add_child(builder, position, size)?;
    if let Err(error) = view.hide() {
        return match view.close() {
            Ok(()) => Err(error.into()),
            Err(close_error) => Err(AppError::AddRollbackFailed(format!(
                "{error}; {close_error}"
            ))),
        };
    }
    Ok(view)
}

fn logical_inner_size(window: &Window) -> Result<LogicalSize<f64>, AppError> {
    let scale_factor = window.scale_factor()?;
    Ok(window.inner_size()?.to_logical(scale_factor))
}

fn account_webview_bounds(
    window_size: LogicalSize<f64>,
) -> (LogicalPosition<f64>, LogicalSize<f64>) {
    let sidebar_width = window_size.width * SIDEBAR_WIDTH_RATIO;
    (
        LogicalPosition::new(sidebar_width, 0.0),
        LogicalSize::new(window_size.width - sidebar_width, window_size.height),
    )
}

fn activate_account_webview(window: &Window, id: Uuid) -> Result<(), AppError> {
    let target_label = account_webview_label(id);
    let mut target = None;
    for view in window.webviews() {
        if !view.label().starts_with(ACCOUNT_VIEW_PREFIX) {
            continue;
        }
        if view.label() == target_label {
            target = Some(view.clone());
        } else {
            view.hide()?;
        }
    }
    let target = target.ok_or(AppError::AccountWebviewNotFound)?;
    target.show()?;
    target.set_focus()?;
    Ok(())
}

fn find_account_webview(window: &Window, id: Uuid) -> Option<Webview> {
    let label = account_webview_label(id);
    window
        .webviews()
        .into_iter()
        .find(|view| view.label() == label)
}

fn start_message_poll_scheduler(app: AppHandle, window: Window) {
    tauri::async_runtime::spawn(async move {
        loop {
            let state = app.state::<AppState>();
            if let Err(error) = dispatch_due_message_poll(&app, &window, &state).await {
                eprintln!("Message poll scheduler failed: {error}");
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    });
}

async fn dispatch_due_message_poll(
    app: &AppHandle,
    window: &Window,
    state: &AppState,
) -> Result<(), AppError> {
    let accounts = state.store.lock().await.accounts.clone();
    let account_ids = accounts
        .iter()
        .map(|account| account.id)
        .collect::<Vec<_>>();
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
    let Some(view) = find_account_webview(window, request.account_id) else {
        if let Some(crate::message_polling::PollCompletion::Error { retry_after }) = state
            .message_poller
            .complete(
                request.account_id,
                request.poll_id,
                crate::message_polling::PollOutcome::Error,
                Instant::now(),
            )
            .await
        {
            emit_message_poll_failure(app, account.label.clone(), retry_after);
        }
        return Ok(());
    };

    let expected_origin = validate_directory_wilma_url(&account.url)?.origin();
    if view.url()?.origin() != expected_origin {
        state
            .message_poller
            .defer(
                request.account_id,
                request.poll_id,
                Duration::from_secs(60),
                Instant::now(),
            )
            .await;
        return Ok(());
    }

    let poll_id = serde_json::to_string(&request.poll_id.to_string())?;
    let script = format!("window.__WILMA_DESKTOP_POLL_MESSAGES__?.({poll_id});");
    if let Err(error) = view.eval(&script) {
        let completion = state
            .message_poller
            .complete(
                request.account_id,
                request.poll_id,
                crate::message_polling::PollOutcome::Error,
                Instant::now(),
            )
            .await;
        eprintln!(
            "Could not start message poll for {}: {error}",
            account.label
        );
        if let Some(crate::message_polling::PollCompletion::Error { retry_after }) = completion {
            emit_message_poll_failure(app, account.label.clone(), retry_after);
        }
    }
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
    let (title, body) = if language == Language::Fi {
        let message_count = if new_messages == 1 {
            "uusi viesti"
        } else {
            "uutta viestiä"
        };
        (
            "Uusia Wilma-viestejä",
            format!("{}: {} {message_count}", account.label, new_messages),
        )
    } else {
        let message_count = if new_messages == 1 {
            "new message"
        } else {
            "new messages"
        };
        (
            "New Wilma messages",
            format!("{}: {} {message_count}", account.label, new_messages),
        )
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
    let (title, body) = if language == Language::Fi {
        (
            "Wilma-kirjautuminen vanhentui",
            format!(
                "{}: Kirjaudu uudelleen jatkaaksesi viestien päivitystä.",
                account.label
            ),
        )
    } else {
        (
            "Wilma sign-in expired",
            format!(
                "{}: Sign in again to resume message updates.",
                account.label
            ),
        )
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
        .ok_or(AppError::AccountWebviewNotFound)?;
    let state = app.state::<AppState>();
    let mut store = state.store.lock().await;
    let account = store
        .accounts
        .iter()
        .find(|account| account.id == id)
        .ok_or(AppError::AccountNotFound)?;
    let mut messages_url = validate_directory_wilma_url(&account.url)?;
    messages_url.set_path("/messages");
    messages_url.set_query(None);
    messages_url.set_fragment(None);
    select_account_locked(&window, &state, &mut store, id)?;
    find_account_webview(&window, id)
        .ok_or(AppError::AccountWebviewNotFound)?
        .navigate(messages_url)?;
    drop(store);
    window.show()?;
    window.set_focus()?;
    Ok(())
}

fn show_main_window(app: &AppHandle) {
    let result = app
        .get_window("main")
        .ok_or(AppError::AccountWebviewNotFound)
        .and_then(|window| {
            window.show()?;
            window.set_focus()?;
            Ok(())
        });
    if let Err(error) = result {
        emit_native_status(app, format!("Could not show the main window: {error}"));
    }
}

fn handle_tray_menu_event(app: &AppHandle, event_id: String) {
    match event_id.as_str() {
        "tray-open" => show_main_window(app),
        "tray-quit" => app.exit(0),
        "tray-pause-notifications" | "tray-minimize-to-tray" => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let state = app.state::<AppState>();
                let result = toggle_tray_preference(&app, &state, event_id.as_str()).await;
                if let Err(error) = result {
                    emit_native_status(&app, format!("Could not update tray settings: {error}"));
                }
            });
        }
        id if id.starts_with("tray-account-") => {
            let Ok(account_id) = Uuid::parse_str(&id["tray-account-".len()..]) else {
                return;
            };
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let state = app.state::<AppState>();
                let result = select_account_from_tray(&app, &state, account_id).await;
                if let Err(error) = result {
                    emit_native_status(
                        &app,
                        format!("Could not open the selected account: {error}"),
                    );
                }
            });
        }
        _ => {}
    }
}

async fn select_account_from_tray(
    app: &AppHandle,
    state: &AppState,
    id: Uuid,
) -> Result<(), AppError> {
    let window = app
        .get_window("main")
        .ok_or(AppError::AccountWebviewNotFound)?;
    let response = {
        let mut store = state.store.lock().await;
        select_account_locked(&window, state, &mut store, id)?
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

fn build_tray_menu(
    app: &AppHandle,
    language: Language,
    accounts: &[Account],
    preferences: &NotificationPreferences,
    counts: &HashMap<Uuid, u64>,
    expired_accounts: &HashSet<Uuid>,
    online: bool,
) -> Result<Menu<tauri::Wry>, AppError> {
    let finnish = language == Language::Fi;
    let menu = Menu::new(app)?;
    menu.append(&MenuItem::with_id(
        app,
        "tray-open",
        if finnish { "Avaa" } else { "Open" },
        true,
        None::<&str>,
    )?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;

    for account in accounts {
        let status = if expired_accounts.contains(&account.id) {
            if finnish {
                "Kirjaudu uudelleen"
            } else {
                "Sign in again"
            }
            .to_owned()
        } else if !online {
            if finnish {
                "Ei verkkoyhteyttä"
            } else {
                "Offline"
            }
            .to_owned()
        } else {
            let count = counts.get(&account.id).copied().unwrap_or(0);
            if finnish {
                format!("{count} uutta listan katselun jälkeen")
            } else {
                format!("{count} new since viewing the list")
            }
        };
        menu.append(&MenuItem::with_id(
            app,
            format!("tray-account-{}", account.id),
            format!("{} — {status}", account.label),
            true,
            None::<&str>,
        )?)?;
    }

    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&CheckMenuItem::with_id(
        app,
        "tray-pause-notifications",
        if finnish {
            "Keskeytä ilmoitukset"
        } else {
            "Pause notifications"
        },
        true,
        preferences.paused,
        None::<&str>,
    )?)?;
    menu.append(&CheckMenuItem::with_id(
        app,
        "tray-minimize-to-tray",
        if finnish {
            "Sulje ilmaisinalueelle"
        } else {
            "Minimize to tray on close"
        },
        true,
        preferences.minimize_to_tray,
        None::<&str>,
    )?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(
        app,
        "tray-quit",
        if finnish { "Lopeta" } else { "Quit" },
        true,
        None::<&str>,
    )?)?;
    Ok(menu)
}

async fn refresh_tray(app: &AppHandle, state: &AppState) -> Result<(), AppError> {
    let (accounts, language, preferences) = {
        let store = state.store.lock().await;
        (
            store.accounts.clone(),
            store.language,
            store.notification_preferences.clone(),
        )
    };
    let account_ids = accounts
        .iter()
        .map(|account| account.id)
        .collect::<Vec<_>>();
    let (online, expired_accounts) = state.message_poller.status(&account_ids).await;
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
    let menu = build_tray_menu(
        app,
        language,
        &accounts,
        &preferences,
        &counts,
        &expired_accounts,
        online,
    )?;
    let icon = badged_tray_image(app, total_new)?;
    let tooltip = if language == Language::Fi {
        format!("Wilma Desktop — {total_new} uutta viestiä listan katselun jälkeen")
    } else {
        format!("Wilma Desktop — {total_new} new since viewing Messages")
    };
    let tray_guard = state
        .tray_icon
        .lock()
        .map_err(|_| AppError::TrayStateUnavailable)?;
    if let Some(tray) = tray_guard.as_ref() {
        tray.set_menu(Some(menu))?;
        tray.set_icon(Some(icon))?;
        tray.set_tooltip(Some(tooltip))?;
    }
    Ok(())
}

fn badged_tray_image(app: &AppHandle, count: u64) -> Result<Image<'static>, AppError> {
    let icon = app.default_window_icon().ok_or(AppError::MissingTrayIcon)?;
    Ok(draw_tray_badge(icon, count))
}

fn draw_tray_badge(base: &Image<'_>, count: u64) -> Image<'static> {
    let width = base.width() as usize;
    let height = base.height() as usize;
    let mut rgba = base.rgba().to_vec();
    if count > 0 && width > 0 && height > 0 {
        let diameter = (width.min(height) / 2).max(8);
        let radius = diameter / 2;
        let center_x = width.saturating_sub(radius + 1);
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
    Image::new_owned(rgba, base.width(), base.height())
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

fn account_webview_label(id: Uuid) -> String {
    format!("{ACCOUNT_VIEW_PREFIX}{}", id.simple())
}

fn account_profile_dir(profiles_dir: &Path, id: Uuid) -> PathBuf {
    profiles_dir.join(id.to_string())
}

async fn close_and_remove_profile(
    app: &AppHandle,
    view: &Webview,
    profiles_dir: &Path,
    id: Uuid,
) -> Result<(), AppError> {
    view.close()?;
    remove_account_profile(app, profiles_dir, id).await
}

async fn remove_account_profile(
    app: &AppHandle,
    profiles_dir: &Path,
    id: Uuid,
) -> Result<(), AppError> {
    #[cfg(not(target_os = "macos"))]
    let _ = app;

    #[cfg(target_os = "macos")]
    remove_webkit_profile(app, id).await?;

    let path = account_profile_dir(profiles_dir, id);
    tokio::time::sleep(Duration::from_millis(200)).await;
    remove_profile_directory(path).await
}

async fn remove_profile_directory(path: PathBuf) -> Result<(), AppError> {
    let mut attempt = 0;
    loop {
        let path_to_remove = path.clone();
        let result =
            tauri::async_runtime::spawn_blocking(move || fs::remove_dir_all(path_to_remove))
                .await?;
        match result {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => {
                attempt += 1;
                if attempt >= 5 {
                    return Err(error.into());
                }
                tokio::time::sleep(Duration::from_millis(100 * attempt)).await;
            }
        }
    }
}

#[cfg(target_os = "macos")]
async fn remove_webkit_profile(app: &AppHandle, id: Uuid) -> Result<(), AppError> {
    let mut attempt = 0;
    loop {
        match app.remove_profile(*id.as_bytes()).await {
            Ok(()) => return Ok(()),
            Err(error) => {
                attempt += 1;
                if attempt >= 5 {
                    return Err(error.into());
                }
                tokio::time::sleep(Duration::from_millis(100 * attempt)).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        account_webview_bounds, calculate_zoom, draw_tray_badge, load_settings,
        parse_quiet_hours_time, persist_settings, quiet_hours_active, remove_profile_directory,
        school_directory_origins, should_send_message_notification, validate_debug_capture,
        validate_directory_wilma_url, validate_wilma_url, Account, AccountStore, Language,
        NotificationPreferences, MAX_ZOOM, MIN_ZOOM,
    };
    use std::collections::HashMap;
    use std::fs;
    use tauri::image::Image;
    use tauri::LogicalSize;
    use uuid::Uuid;

    #[test]
    fn accepts_https_wilma_url() {
        let url = validate_wilma_url("https://helsinki.inschool.fi").expect("valid URL");
        assert_eq!(url.host_str(), Some("helsinki.inschool.fi"));
    }

    #[test]
    fn new_accounts_must_match_the_bundled_school_directory() {
        assert_eq!(
            school_directory_origins().expect("valid directory").len(),
            475
        );
        assert!(validate_directory_wilma_url("https://helsinki.inschool.fi").is_ok());
        assert!(validate_directory_wilma_url("https://example.com").is_err());
    }

    #[test]
    fn rejects_non_https_and_embedded_credentials() {
        assert!(validate_wilma_url("http://school.inschool.fi").is_err());
        assert!(validate_wilma_url("https://user:secret@school.inschool.fi").is_err());
    }

    #[test]
    fn zoom_adjustment_stays_within_supported_range() {
        assert_eq!(calculate_zoom(1.0, 1), 1.1);
        assert_eq!(calculate_zoom(1.0, -1), 0.9);
        assert_eq!(calculate_zoom(MAX_ZOOM, 1), MAX_ZOOM);
        assert_eq!(calculate_zoom(MIN_ZOOM, -1), MIN_ZOOM);
    }

    #[test]
    fn account_webview_bounds_match_the_sidebar_at_resized_window_sizes() {
        let (position, size) = account_webview_bounds(LogicalSize::new(800.0, 600.0));

        assert_eq!(position.x, 180.0);
        assert_eq!(position.y, 0.0);
        assert_eq!(size.width, 620.0);
        assert_eq!(size.height, 600.0);
    }

    #[test]
    fn settings_restore_active_account_and_per_account_zoom() {
        let directory = std::env::temp_dir().join(format!("wilma-settings-{}", Uuid::new_v4()));
        fs::create_dir_all(&directory).expect("create settings directory");
        let path = directory.join("settings.json");
        let id = Uuid::new_v4();
        let account = Account {
            id,
            label: "School".to_owned(),
            url: "https://school.inschool.fi".to_owned(),
        };
        let store = AccountStore {
            accounts: vec![account.clone()],
            active_id: Some(id),
            zoom_levels: HashMap::from([(id, 1.3)]),
            language: Language::Fi,
            notice_acknowledged: true,
            debug_capture_enabled: true,
            notification_preferences: NotificationPreferences {
                messages_enabled: false,
                account_enabled: HashMap::from([(id, false)]),
                quiet_hours_enabled: true,
                quiet_hours_start: 21 * 60,
                quiet_hours_end: 6 * 60,
                minimize_to_tray: false,
                paused: true,
            },
        };

        persist_settings(&path, &store).expect("save settings");
        let settings = load_settings(&path, &[account]).expect("load settings");

        assert_eq!(settings.active_id, Some(id));
        assert_eq!(settings.zoom_levels.get(&id), Some(&1.3));
        assert_eq!(settings.language, Language::Fi);
        assert!(settings.notice_acknowledged);
        assert!(settings.debug_capture_enabled);
        assert!(!settings.notification_preferences.messages_enabled);
        assert_eq!(
            settings.notification_preferences.account_enabled.get(&id),
            Some(&false)
        );
        assert_eq!(settings.notification_preferences.quiet_hours_start, 21 * 60);
        assert_eq!(settings.notification_preferences.quiet_hours_end, 6 * 60);
        assert!(!settings.notification_preferences.minimize_to_tray);
        assert!(settings.notification_preferences.paused);
        fs::remove_dir_all(directory).expect("remove settings directory");
    }

    #[test]
    fn older_settings_default_to_english_and_show_the_notice() {
        let directory = std::env::temp_dir().join(format!("wilma-settings-{}", Uuid::new_v4()));
        fs::create_dir_all(&directory).expect("create settings directory");
        let path = directory.join("settings.json");
        fs::write(&path, r#"{"activeId":null,"zoomLevels":{}}"#).expect("write old settings");

        let settings = load_settings(&path, &[]).expect("load old settings");

        assert_eq!(settings.language, Language::En);
        assert!(!settings.notice_acknowledged);
        assert!(!settings.debug_capture_enabled);
        assert!(settings.notification_preferences.messages_enabled);
        assert!(settings.notification_preferences.minimize_to_tray);
        assert!(!settings.notification_preferences.quiet_hours_enabled);
        fs::remove_dir_all(directory).expect("remove settings directory");
    }

    #[test]
    fn quiet_hours_handle_day_rollover_and_validate_local_times() {
        assert!(quiet_hours_active(23 * 60, true, 22 * 60, 7 * 60));
        assert!(quiet_hours_active(6 * 60, true, 22 * 60, 7 * 60));
        assert!(!quiet_hours_active(7 * 60, true, 22 * 60, 7 * 60));
        assert!(!quiet_hours_active(12 * 60, true, 22 * 60, 7 * 60));
        assert!(quiet_hours_active(12 * 60, true, 9 * 60, 17 * 60));
        assert!(!quiet_hours_active(12 * 60, false, 9 * 60, 17 * 60));
        assert_eq!(parse_quiet_hours_time("07:05").unwrap(), 7 * 60 + 5);
        assert!(parse_quiet_hours_time("24:00").is_err());
        assert!(parse_quiet_hours_time("7:05").is_err());
    }

    #[test]
    fn message_notification_toggles_are_honored() {
        let id = Uuid::new_v4();
        let mut preferences = NotificationPreferences::default();
        assert!(should_send_message_notification(&preferences, id).expect("notifications enabled"));

        preferences.messages_enabled = false;
        assert!(!should_send_message_notification(&preferences, id)
            .expect("global notification toggle"));
        preferences.messages_enabled = true;
        preferences.paused = true;
        assert!(!should_send_message_notification(&preferences, id).expect("tray pause toggle"));
        preferences.paused = false;
        preferences.account_enabled.insert(id, false);
        assert!(!should_send_message_notification(&preferences, id)
            .expect("per-account notification toggle"));
    }

    #[test]
    fn tray_badge_preserves_icon_size_and_marks_nonzero_counts() {
        let icon = Image::new_owned(vec![0; 16 * 16 * 4], 16, 16);
        let plain = draw_tray_badge(&icon, 0);
        let badged = draw_tray_badge(&icon, 42);

        assert_eq!((plain.width(), plain.height()), (16, 16));
        assert_eq!(plain.rgba(), icon.rgba());
        assert_eq!((badged.width(), badged.height()), (16, 16));
        assert_ne!(badged.rgba(), icon.rgba());
    }

    #[test]
    fn debug_capture_accepts_known_same_origin_json_list_gets() {
        assert!(validate_debug_capture(
            "https://helsinki.inschool.fi/messages/index_json",
            "https://helsinki.inschool.fi",
            "GET",
            200,
            r#"{"messages":[]}"#
        )
        .is_ok());
        assert!(validate_debug_capture(
            "https://helsinki.inschool.fi/messages/list",
            "https://helsinki.inschool.fi",
            "GET",
            200,
            r#"{"messages":[]}"#
        )
        .is_ok());
        assert!(validate_debug_capture(
            "https://other.inschool.fi/messages/index_json",
            "https://helsinki.inschool.fi",
            "GET",
            200,
            "[]"
        )
        .is_err());
        assert!(validate_debug_capture(
            "https://helsinki.inschool.fi/messages/123/index_json",
            "https://helsinki.inschool.fi",
            "GET",
            200,
            "{}"
        )
        .is_err());
        assert!(validate_debug_capture(
            "https://helsinki.inschool.fi/messages?format=index_json",
            "https://helsinki.inschool.fi",
            "GET",
            200,
            r#"{"messages":[]}"#
        )
        .is_ok());
        for token_url in [
            "https://helsinki.inschool.fi/token?format=index_json",
            "https://helsinki.inschool.fi/preferences/token?format=index_json",
        ] {
            assert!(validate_debug_capture(
                token_url,
                "https://helsinki.inschool.fi",
                "GET",
                200,
                "{}"
            )
            .is_err());
        }
        assert!(validate_debug_capture(
            "https://helsinki.inschool.fi/messages/list",
            "https://helsinki.inschool.fi",
            "POST",
            200,
            r#"{"messages":[]}"#
        )
        .is_err());
    }

    #[test]
    fn debug_capture_rejects_invalid_json_and_credential_fields() {
        assert!(validate_debug_capture(
            "https://helsinki.inschool.fi/schedule/index_json",
            "https://helsinki.inschool.fi",
            "GET",
            200,
            "<html></html>"
        )
        .is_err());
        assert!(validate_debug_capture(
            "https://helsinki.inschool.fi/schedule/index_json",
            "https://helsinki.inschool.fi",
            "GET",
            200,
            r#"{"session_token":"secret"}"#
        )
        .is_err());
    }

    #[test]
    fn debug_capture_rejects_non_get_and_oversized_responses() {
        assert!(validate_debug_capture(
            "https://helsinki.inschool.fi/exams/index_json",
            "https://helsinki.inschool.fi",
            "POST",
            200,
            "{}"
        )
        .is_err());

        let body = format!("[\"{}\"]", "x".repeat(2 * 1024 * 1024));
        assert!(validate_debug_capture(
            "https://helsinki.inschool.fi/exams/index_json",
            "https://helsinki.inschool.fi",
            "GET",
            200,
            &body
        )
        .is_err());
    }

    #[test]
    fn profile_cleanup_removes_nested_data() {
        let profile_dir =
            std::env::temp_dir().join(format!("wilma-profile-cleanup-{}", Uuid::new_v4()));
        fs::create_dir_all(profile_dir.join("nested")).expect("create test profile");
        fs::write(profile_dir.join("nested").join("cookie-data"), b"test")
            .expect("write test profile data");

        tauri::async_runtime::block_on(remove_profile_directory(profile_dir.clone()))
            .expect("remove test profile");

        assert!(!profile_dir.exists());
    }
}
