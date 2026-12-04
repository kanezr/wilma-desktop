use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    sync::OnceLock,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use tauri::{
    async_runtime::Mutex, AppHandle, LogicalPosition, LogicalSize, Manager, State, Webview,
    WebviewBuilder, WebviewUrl, Window,
};
use thiserror::Error;
use url::Url;
use uuid::Uuid;

const SIDEBAR_WIDTH: f64 = 270.0;
const INITIAL_WINDOW_WIDTH: f64 = 1200.0;
const INITIAL_WINDOW_HEIGHT: f64 = 800.0;
const ACCOUNT_VIEW_PREFIX: &str = "wilma-";
const DEFAULT_ZOOM: f64 = 1.0;
const MIN_ZOOM: f64 = 0.5;
const MAX_ZOOM: f64 = 2.0;
const MAX_ACCOUNT_LABEL_CHARS: usize = 120;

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
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct PersistedSettings {
    active_id: Option<Uuid>,
    zoom_levels: HashMap<Uuid, f64>,
    language: Language,
    notice_acknowledged: bool,
}

pub struct AppState {
    store: Mutex<AccountStore>,
    accounts_file: PathBuf,
    settings_file: PathBuf,
    profiles_dir: PathBuf,
}

pub fn setup(app: &mut tauri::App) -> Result<(), AppError> {
    let app_data_dir = app.path().app_local_data_dir()?;
    let profiles_dir = app_data_dir.join("account-webviews");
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
    };
    let active_id = store.active_id;
    let zoom_levels = store.zoom_levels.clone();
    let language = store.language;
    persist_settings(&settings_file, &store)?;
    if !app.manage(AppState {
        store: Mutex::new(store),
        accounts_file,
        settings_file,
        profiles_dir: profiles_dir.clone(),
    }) {
        return Err(AppError::InvalidAccountStore);
    }

    let window = Window::builder(app, "main")
        .title("Wilma Desktop")
        .inner_size(INITIAL_WINDOW_WIDTH, INITIAL_WINDOW_HEIGHT)
        .min_inner_size(800.0, 600.0)
        .menu(crate::build_menu(app.handle(), language)?)
        .on_menu_event(|window, event| {
            super::dispatch_menu_event(window, event.id().as_ref().to_owned());
        })
        .build()?;

    let shell = WebviewBuilder::new("shell", WebviewUrl::App("index.html".into())).auto_resize();
    window.add_child(
        shell,
        LogicalPosition::new(0.0, 0.0),
        LogicalSize::new(INITIAL_WINDOW_WIDTH, INITIAL_WINDOW_HEIGHT),
    )?;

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
    Ok(accounts_response(&store))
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
    remove_account_profile(&app, &state.profiles_dir, id).await?;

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
    persist_settings(&state.settings_file, &store)?;

    Ok(AccountsResponse {
        accounts: store.accounts.clone(),
        active_id: store.active_id,
        language: store.language,
        notice_acknowledged: store.notice_acknowledged,
    })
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
    Ok(settings)
}

fn persist_settings(path: &Path, store: &AccountStore) -> Result<(), AppError> {
    let settings = PersistedSettings {
        active_id: store.active_id,
        zoom_levels: store.zoom_levels.clone(),
        language: store.language,
        notice_acknowledged: store.notice_acknowledged,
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

    let view = window.add_child(
        builder,
        LogicalPosition::new(SIDEBAR_WIDTH, 0.0),
        LogicalSize::new(INITIAL_WINDOW_WIDTH - SIDEBAR_WIDTH, INITIAL_WINDOW_HEIGHT),
    )?;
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
        calculate_zoom, load_settings, persist_settings, remove_profile_directory,
        school_directory_origins, validate_directory_wilma_url, validate_wilma_url, Account,
        AccountStore, Language, MAX_ZOOM, MIN_ZOOM,
    };
    use std::collections::HashMap;
    use std::fs;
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
        };

        persist_settings(&path, &store).expect("save settings");
        let settings = load_settings(&path, &[account]).expect("load settings");

        assert_eq!(settings.active_id, Some(id));
        assert_eq!(settings.zoom_levels.get(&id), Some(&1.3));
        assert_eq!(settings.language, Language::Fi);
        assert!(settings.notice_acknowledged);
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
        fs::remove_dir_all(directory).expect("remove settings directory");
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
