use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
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
    #[error("Enter an account label between 1 and 60 characters.")]
    InvalidAccountLabel,
    #[error("The account identifier is invalid.")]
    InvalidAccountId,
    #[error("The requested account does not exist.")]
    AccountNotFound,
    #[error("The stored account list contains invalid or duplicate accounts.")]
    InvalidAccountStore,
    #[error("This command is only available to the desktop shell.")]
    UnauthorizedWebview,
    #[error("The account's Wilma webview could not be found.")]
    AccountWebviewNotFound,
    #[error("Could not finish saving the account because cleanup also failed: {0}")]
    AddRollbackFailed(String),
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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountsResponse {
    accounts: Vec<Account>,
    active_id: Option<Uuid>,
}

#[derive(Default)]
struct AccountStore {
    accounts: Vec<Account>,
    active_id: Option<Uuid>,
}

pub struct AppState {
    store: Mutex<AccountStore>,
    accounts_file: PathBuf,
    profiles_dir: PathBuf,
}

pub fn setup(app: &mut tauri::App) -> Result<(), AppError> {
    let app_data_dir = app.path().app_local_data_dir()?;
    let profiles_dir = app_data_dir.join("account-webviews");
    let accounts_file = app_data_dir.join("accounts.json");
    fs::create_dir_all(&profiles_dir)?;

    let accounts = load_accounts(&accounts_file)?;
    let active_id = accounts.first().map(|account| account.id);
    if !app.manage(AppState {
        store: Mutex::new(AccountStore {
            accounts: accounts.clone(),
            active_id,
        }),
        accounts_file,
        profiles_dir: profiles_dir.clone(),
    }) {
        return Err(AppError::InvalidAccountStore);
    }

    let window = Window::builder(app, "main")
        .title("Wilma Desktop")
        .inner_size(INITIAL_WINDOW_WIDTH, INITIAL_WINDOW_HEIGHT)
        .min_inner_size(800.0, 600.0)
        .build()?;

    let shell = WebviewBuilder::new("shell", WebviewUrl::App("index.html".into())).auto_resize();
    window.add_child(
        shell,
        LogicalPosition::new(0.0, 0.0),
        LogicalSize::new(INITIAL_WINDOW_WIDTH, INITIAL_WINDOW_HEIGHT),
    )?;

    for account in &accounts {
        create_account_webview(&window, &profiles_dir, account)?;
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
    })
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
    let url = validate_wilma_url(&url)?.to_string();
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
    let account = store
        .accounts
        .iter()
        .find(|account| account.id == id)
        .cloned()
        .ok_or(AppError::AccountNotFound)?;

    if find_account_webview(&window, id).is_none() {
        create_account_webview(&window, &state.profiles_dir, &account)?;
    }
    activate_account_webview(&window, id)?;
    store.active_id = Some(id);

    Ok(AccountsResponse {
        accounts: store.accounts.clone(),
        active_id: store.active_id,
    })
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
        store.active_id = store.accounts.first().map(|account| account.id);
        if let Some(active_id) = store.active_id {
            activate_account_webview(&window, active_id)?;
        }
    }

    Ok(AccountsResponse {
        accounts: store.accounts.clone(),
        active_id: store.active_id,
    })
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

fn persist_accounts(path: &Path, accounts: &[Account]) -> Result<(), AppError> {
    let contents = serde_json::to_vec_pretty(accounts)?;
    fs::write(path, contents)?;
    Ok(())
}

fn validate_label(label: &str) -> Result<String, AppError> {
    let label = label.trim();
    if label.is_empty() || label.chars().count() > 60 || label.chars().any(char::is_control) {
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

fn create_account_webview(
    window: &Window,
    profiles_dir: &Path,
    account: &Account,
) -> Result<Webview, AppError> {
    let url = validate_wilma_url(&account.url)?;
    let profile_dir = account_profile_dir(profiles_dir, account.id);
    fs::create_dir_all(&profile_dir)?;

    let mut builder =
        WebviewBuilder::new(account_webview_label(account.id), WebviewUrl::External(url))
            .data_directory(profile_dir)
            .auto_resize()
            .focused(false);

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
    use super::{remove_profile_directory, validate_wilma_url};
    use std::fs;
    use uuid::Uuid;

    #[test]
    fn accepts_https_wilma_url() {
        let url = validate_wilma_url("https://school.inschool.fi").expect("valid URL");
        assert_eq!(url.host_str(), Some("school.inschool.fi"));
    }

    #[test]
    fn rejects_non_https_and_embedded_credentials() {
        assert!(validate_wilma_url("http://school.inschool.fi").is_err());
        assert!(validate_wilma_url("https://user:secret@school.inschool.fi").is_err());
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
