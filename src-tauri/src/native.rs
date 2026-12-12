use std::{collections::HashMap, sync::Arc};

use chrono::NaiveDate;
use keyring::{Entry, Error as KeyringError};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State, Webview};
use thiserror::Error;
use tokio::sync::Mutex;
use uuid::Uuid;
use wilma_core::{
    AttendanceRange, AttendanceReport, Bulletin, Credentials, Message, MessageFolder, MessageList,
    Overview, PrintableMessage, Role, WeekSchedule, WilmaClient, WilmaError,
};
use zeroize::Zeroizing;

use crate::accounts::{self, AppError, AppState};

const KEYRING_SERVICE: &str = "fi.wilmadesktop.client.native";
const MAX_RESTORE_ATTEMPTS: u8 = 2;
const RESTORE_RETRY_DELAY: std::time::Duration = std::time::Duration::from_secs(30);

#[derive(Default)]
pub struct NativeState {
    sessions: Mutex<HashMap<Uuid, Arc<Mutex<NativeSession>>>>,
    login_locks: Mutex<HashMap<Uuid, Arc<Mutex<()>>>>,
    restore_attempts: Mutex<HashMap<Uuid, RestoreAttempt>>,
}

pub(crate) async fn tray_quick_look(
    state: &NativeState,
    id: Uuid,
    date: NaiveDate,
) -> Result<
    (
        Result<WeekSchedule, NativeError>,
        Result<usize, NativeError>,
    ),
    NativeError,
> {
    let session = required_session(state, id).await?;
    let mut session = session.lock().await;
    check_session(&session)?;

    let role = selected_role(&session);
    let user_id = selected_user_id(&session);
    let schedule = if let Some(role) = role {
        session.client.get_schedule_for_student(date, &role).await
    } else {
        session.client.get_schedule(date, user_id.as_deref()).await
    };
    let schedule = complete_request(&mut session, schedule);

    let messages = session
        .client
        .get_messages(MessageFolder::Inbox, user_id.as_deref())
        .await;
    let unread_count = complete_request(&mut session, messages).map(|messages| {
        messages
            .messages
            .iter()
            .filter(|message| message.is_unread())
            .count()
    });

    Ok((schedule, unread_count))
}

fn delete_credentials(id: Uuid) -> Result<(), KeyringError> {
    let entry = Entry::new(KEYRING_SERVICE, &id.to_string())?;
    match entry.delete_credential() {
        Ok(()) | Err(KeyringError::NoEntry) => Ok(()),
        Err(error) => Err(error),
    }
}

pub(crate) fn has_remembered_credentials(id: Uuid) -> Result<bool, AppError> {
    let entry = Entry::new(KEYRING_SERVICE, &id.to_string())
        .map_err(|error| AppError::CredentialStore(error.to_string()))?;
    match entry.get_password() {
        Ok(secret) => {
            drop(Zeroizing::new(secret));
            Ok(true)
        }
        Err(KeyringError::NoEntry) => Ok(false),
        Err(error) => Err(AppError::CredentialStore(error.to_string())),
    }
}

pub(crate) fn remove_saved_credentials(id: Uuid) -> Result<(), AppError> {
    delete_credentials(id).map_err(|error| AppError::CredentialStore(error.to_string()))
}

#[derive(Default)]
struct RestoreAttempt {
    count: u8,
    retry_at: Option<tokio::time::Instant>,
}

struct NativeSession {
    client: WilmaClient,
    roles: Vec<Role>,
    selected_role: Option<usize>,
    session_conflict: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeLoginResponse {
    roles: Vec<Role>,
    selected_role: Option<usize>,
}

#[derive(Serialize)]
pub struct NativeMessageList {
    messages: Vec<NativeMessage>,
    skipped_invalid_items: usize,
}

#[derive(Serialize)]
struct NativeMessage {
    #[serde(rename = "Id")]
    id: u64,
    #[serde(rename = "Subject")]
    subject: String,
    #[serde(rename = "TimeStamp")]
    timestamp: Option<chrono::NaiveDateTime>,
    #[serde(rename = "Folder")]
    folder: String,
    #[serde(rename = "Sender")]
    sender: String,
    #[serde(rename = "Status")]
    status: Option<i64>,
    #[serde(rename = "CachedPreview")]
    cached_preview: Option<String>,
}

impl NativeMessage {
    fn from_message(message: Message, cached_preview: Option<String>) -> Self {
        Self {
            id: message.id,
            subject: message.subject,
            timestamp: message.timestamp,
            folder: message.folder,
            sender: message.sender,
            status: message.status,
            cached_preview,
        }
    }
}

#[derive(Deserialize)]
struct StoredCredentials {
    username: String,
    password: String,
}

#[derive(Serialize)]
struct CredentialsToStore<'a> {
    username: &'a str,
    password: &'a str,
}

#[derive(Debug, Error)]
pub enum NativeError {
    #[error(transparent)]
    Account(#[from] AppError),
    #[error(transparent)]
    Wilma(#[from] WilmaError),
    #[error("No native sign-in is saved for this account.")]
    CredentialsMissing,
    #[error("The operating system credential manager failed: {0}")]
    CredentialStore(String),
    #[error("The saved native sign-in could not be decoded.")]
    InvalidCredentials,
    #[error("The selected Wilma role does not exist.")]
    RoleNotFound,
    #[error("Enter a schedule date in YYYY-MM-DD format.")]
    InvalidDate,
    #[error("Choose a supported attendance range with valid date values.")]
    InvalidAttendanceRange,
    #[error("Enter a search query of 1 to 200 characters.")]
    InvalidSearchQuery,
}

impl Serialize for NativeError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

#[tauri::command]
pub async fn authenticate_native_account(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    native_state: State<'_, NativeState>,
    id: String,
    username: String,
    password: String,
    remember_me: bool,
) -> Result<NativeLoginResponse, NativeError> {
    let password = Zeroizing::new(password);
    accounts::ensure_shell(&webview)?;
    let id = parse_account_id(&id)?;
    let url = state.account_url(id).await?;
    let login_lock = account_login_lock(&native_state, id).await;
    let _login_guard = login_lock.lock().await;
    if !remember_me {
        delete_credentials(id).map_err(|error| NativeError::CredentialStore(error.to_string()))?;
    }
    let response =
        authenticate_and_cache(&native_state, id, &url, username, password, remember_me).await?;
    drop(_login_guard);
    accounts::refresh_tray_after_session_change(&app, id);
    Ok(response)
}

#[tauri::command]
pub async fn login_native_account(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    native_state: State<'_, NativeState>,
    id: String,
) -> Result<NativeLoginResponse, NativeError> {
    accounts::ensure_shell(&webview)?;
    let id = parse_account_id(&id)?;
    let url = state.account_url(id).await?;
    if let Some(session) = cached_session(&native_state, id).await {
        let response = login_response(&session).await?;
        accounts::refresh_tray_after_session_change(&app, id);
        return Ok(response);
    }

    if !restore_remembered_session(&native_state, id, &url).await? {
        return Err(NativeError::CredentialsMissing);
    }
    let session = required_session(&native_state, id).await?;
    let response = login_response(&session).await?;
    accounts::refresh_tray_after_session_change(&app, id);
    Ok(response)
}

#[tauri::command]
pub async fn set_native_role(
    app: AppHandle,
    webview: Webview,
    native_state: State<'_, NativeState>,
    id: String,
    role_index: usize,
) -> Result<NativeLoginResponse, NativeError> {
    accounts::ensure_shell(&webview)?;
    let id = parse_account_id(&id)?;
    let session = required_session(&native_state, id).await?;
    let response = {
        let mut session = session.lock().await;
        if role_index >= session.roles.len() {
            return Err(NativeError::RoleNotFound);
        }
        session.selected_role = Some(role_index);
        response_for(&session)
    };
    accounts::refresh_tray_after_session_change(&app, id);
    Ok(response)
}

#[tauri::command]
pub async fn get_native_messages(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    native_state: State<'_, NativeState>,
    id: String,
    folder: Option<MessageFolder>,
    acknowledge_new_count: Option<bool>,
) -> Result<NativeMessageList, NativeError> {
    accounts::ensure_shell(&webview)?;
    let id = parse_account_id(&id)?;
    let session = required_session(&native_state, id).await?;
    let mut session = session.lock().await;
    check_session(&session)?;
    let user_id = selected_user_id(&session);
    let result = session
        .client
        .get_messages(folder.unwrap_or_default(), user_id.as_deref())
        .await;
    let messages = complete_request(&mut session, result);
    drop(session);
    let messages = messages?;

    let message_ids = messages
        .messages
        .iter()
        .map(|message| message.id)
        .collect::<Vec<_>>();
    let cache_dir = state.message_cache_dir();
    let cached_previews = tauri::async_runtime::spawn_blocking(move || {
        crate::message_cache::read_cached_message_previews(&cache_dir, id, &message_ids)
    })
    .await
    .map_err(|error| AppError::MessageCacheTaskFailed(error.to_string()))?
    .map_err(AppError::from)?;

    if acknowledge_new_count.unwrap_or(true) {
        accounts::clear_new_message_count(&app, &state, id).await?;
    }
    Ok(NativeMessageList {
        messages: messages
            .messages
            .into_iter()
            .map(|message| {
                let preview = cached_previews.get(&message.id).cloned();
                NativeMessage::from_message(message, preview)
            })
            .collect(),
        skipped_invalid_items: messages.skipped_invalid_items,
    })
}

#[tauri::command]
pub async fn get_native_message(
    webview: Webview,
    state: State<'_, AppState>,
    native_state: State<'_, NativeState>,
    id: String,
    message_id: u64,
) -> Result<PrintableMessage, NativeError> {
    accounts::ensure_shell(&webview)?;
    let id = parse_account_id(&id)?;
    state.account_url(id).await?;

    let cache_dir = state.message_cache_dir();
    let cached = tauri::async_runtime::spawn_blocking(move || {
        crate::message_cache::read_cached_message(&cache_dir, id, message_id)
    })
    .await
    .map_err(|error| AppError::MessageCacheTaskFailed(error.to_string()))?
    .map_err(AppError::from)?;
    if let Some(message) = cached {
        return Ok(message);
    }

    let session = required_session(&native_state, id).await?;
    let mut session = session.lock().await;
    check_session(&session)?;
    let user_id = selected_user_id(&session);
    let result = session
        .client
        .get_printable_message(message_id, user_id.as_deref())
        .await;
    let message = complete_request(&mut session, result)?;
    drop(session);

    let cache_dir = state.message_cache_dir();
    let cached_message = message.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::message_cache::store_message(&cache_dir, id, message_id, &cached_message)
    })
    .await
    .map_err(|error| AppError::MessageCacheTaskFailed(error.to_string()))?
    .map_err(AppError::from)?;

    Ok(message)
}

#[tauri::command]
pub async fn search_cached_messages(
    webview: Webview,
    state: State<'_, AppState>,
    id: String,
    query: String,
) -> Result<Vec<crate::message_cache::CachedMessageSearchResult>, NativeError> {
    accounts::ensure_shell(&webview)?;
    let id = parse_account_id(&id)?;
    state.account_url(id).await?;
    if query.trim().is_empty() || query.chars().count() > 200 {
        return Err(NativeError::InvalidSearchQuery);
    }

    let cache_dir = state.message_cache_dir();
    tauri::async_runtime::spawn_blocking(move || {
        crate::message_cache::search_cached_messages(&cache_dir, id, &query)
    })
    .await
    .map_err(|error| AppError::MessageCacheTaskFailed(error.to_string()))?
    .map_err(AppError::from)
    .map_err(NativeError::from)
}

#[tauri::command]
pub async fn get_native_bulletins(
    webview: Webview,
    native_state: State<'_, NativeState>,
    id: String,
) -> Result<Vec<Bulletin>, NativeError> {
    accounts::ensure_shell(&webview)?;
    let session = required_session(&native_state, parse_account_id(&id)?).await?;
    let mut session = session.lock().await;
    check_session(&session)?;
    let user_id = selected_user_id(&session);
    let result = session.client.get_bulletins(user_id.as_deref()).await;
    complete_request(&mut session, result)
}

#[tauri::command]
pub async fn get_native_bulletin(
    webview: Webview,
    native_state: State<'_, NativeState>,
    id: String,
    news_id: u64,
) -> Result<Bulletin, NativeError> {
    accounts::ensure_shell(&webview)?;
    let session = required_session(&native_state, parse_account_id(&id)?).await?;
    let mut session = session.lock().await;
    check_session(&session)?;
    let user_id = selected_user_id(&session);
    let result = session
        .client
        .get_bulletin(news_id, user_id.as_deref())
        .await;
    complete_request(&mut session, result)
}

#[tauri::command]
pub async fn get_native_overview(
    webview: Webview,
    native_state: State<'_, NativeState>,
    id: String,
) -> Result<Overview, NativeError> {
    accounts::ensure_shell(&webview)?;
    let session = required_session(&native_state, parse_account_id(&id)?).await?;
    let mut session = session.lock().await;
    check_session(&session)?;
    let user_id = selected_user_id(&session);
    let result = session.client.get_overview(user_id.as_deref()).await;
    complete_request(&mut session, result)
}

#[tauri::command]
pub async fn get_native_schedule(
    webview: Webview,
    native_state: State<'_, NativeState>,
    id: String,
    date: String,
) -> Result<WeekSchedule, NativeError> {
    accounts::ensure_shell(&webview)?;
    let date =
        NaiveDate::parse_from_str(&date, "%Y-%m-%d").map_err(|_| NativeError::InvalidDate)?;
    let session = required_session(&native_state, parse_account_id(&id)?).await?;
    let mut session = session.lock().await;
    check_session(&session)?;
    let role = selected_role(&session);
    let user_id = selected_user_id(&session);
    let result = if let Some(role) = role {
        session.client.get_schedule_for_student(date, &role).await
    } else {
        session.client.get_schedule(date, user_id.as_deref()).await
    };
    complete_request(&mut session, result)
}

#[tauri::command]
pub async fn get_native_attendance(
    webview: Webview,
    native_state: State<'_, NativeState>,
    id: String,
    range: Option<String>,
    period: Option<i32>,
    start_date: Option<String>,
    end_date: Option<String>,
) -> Result<AttendanceReport, NativeError> {
    accounts::ensure_shell(&webview)?;
    let range = parse_attendance_range(range, period, start_date, end_date)?;
    let session = required_session(&native_state, parse_account_id(&id)?).await?;
    let mut session = session.lock().await;
    check_session(&session)?;
    let user_id = selected_user_id(&session);
    let result = session
        .client
        .get_attendance(range, user_id.as_deref())
        .await;
    complete_request(&mut session, result)
}

fn parse_attendance_range(
    range: Option<String>,
    period: Option<i32>,
    start_date: Option<String>,
    end_date: Option<String>,
) -> Result<AttendanceRange, NativeError> {
    match range.as_deref().unwrap_or("schoolYear") {
        "fourWeeks" => Ok(AttendanceRange::FourWeeks),
        "autumn" => Ok(AttendanceRange::Autumn),
        "spring" => Ok(AttendanceRange::Spring),
        "schoolYear" => Ok(AttendanceRange::SchoolYear),
        "period" => match period {
            Some(period) if (1..=12).contains(&period) => Ok(AttendanceRange::Period(period)),
            _ => Err(NativeError::InvalidAttendanceRange),
        },
        "custom" => {
            let start = start_date
                .as_deref()
                .and_then(|date| NaiveDate::parse_from_str(date, "%Y-%m-%d").ok())
                .ok_or(NativeError::InvalidAttendanceRange)?;
            let end = end_date
                .as_deref()
                .and_then(|date| NaiveDate::parse_from_str(date, "%Y-%m-%d").ok())
                .ok_or(NativeError::InvalidAttendanceRange)?;
            if start > end {
                return Err(NativeError::InvalidAttendanceRange);
            }
            Ok(AttendanceRange::Custom { start, end })
        }
        _ => Err(NativeError::InvalidAttendanceRange),
    }
}

pub async fn forget_account(app: &AppHandle, id: Uuid) -> Result<(), AppError> {
    delete_credentials(id).map_err(|error| AppError::CredentialStore(error.to_string()))?;
    let state = app.state::<NativeState>();
    state.sessions.lock().await.remove(&id);
    state.login_locks.lock().await.remove(&id);
    state.restore_attempts.lock().await.remove(&id);
    Ok(())
}

pub(crate) async fn restore_remembered_session(
    state: &NativeState,
    id: Uuid,
    url: &str,
) -> Result<bool, NativeError> {
    if cached_session(state, id).await.is_some() {
        return Ok(true);
    }
    let attempt = {
        let mut attempts = state.restore_attempts.lock().await;
        let attempt = attempts.entry(id).or_default();
        let Some(count) = reserve_restore_attempt(attempt, tokio::time::Instant::now()) else {
            return Ok(false);
        };
        count
    };
    let login_lock = account_login_lock(state, id).await;
    let _login_guard = login_lock.lock().await;
    if cached_session(state, id).await.is_some() {
        return Ok(true);
    }
    let (username, password) = match read_credentials(id) {
        Ok(credentials) => credentials,
        Err(NativeError::CredentialsMissing) => {
            state
                .restore_attempts
                .lock()
                .await
                .get_mut(&id)
                .map(|state| {
                    state.count = MAX_RESTORE_ATTEMPTS;
                    state.retry_at = None;
                });
            return Ok(false);
        }
        Err(error) => {
            schedule_restore_retry(state, id, attempt).await;
            return Err(error);
        }
    };
    match authenticate_and_cache(state, id, url, username, password, true).await {
        Ok(_) => Ok(true),
        Err(error) => {
            schedule_restore_retry(state, id, attempt).await;
            Err(error)
        }
    }
}

async fn schedule_restore_retry(state: &NativeState, id: Uuid, attempt: u8) {
    let mut attempts = state.restore_attempts.lock().await;
    if let Some(state) = attempts.get_mut(&id) {
        state.retry_at = (attempt < MAX_RESTORE_ATTEMPTS)
            .then(|| tokio::time::Instant::now() + RESTORE_RETRY_DELAY);
    }
}

fn reserve_restore_attempt(attempt: &mut RestoreAttempt, now: tokio::time::Instant) -> Option<u8> {
    if attempt.count >= MAX_RESTORE_ATTEMPTS
        || attempt.retry_at.is_some_and(|retry_at| now < retry_at)
    {
        return None;
    }
    attempt.count += 1;
    Some(attempt.count)
}

pub(crate) async fn active_session_ids(state: &NativeState) -> Vec<Uuid> {
    state.sessions.lock().await.keys().copied().collect()
}

pub(crate) async fn poll_message_list(
    state: &NativeState,
    id: Uuid,
) -> Result<MessageList, NativeError> {
    let session = required_session(state, id).await?;
    let mut session = session.lock().await;
    check_session(&session)?;
    let user_id = selected_user_id(&session);
    let result = session
        .client
        .get_messages(MessageFolder::Inbox, user_id.as_deref())
        .await;
    complete_request(&mut session, result)
}

async fn authenticate_and_cache(
    native_state: &NativeState,
    id: Uuid,
    url: &str,
    username: String,
    password: Zeroizing<String>,
    remember_me: bool,
) -> Result<NativeLoginResponse, NativeError> {
    let mut client = WilmaClient::with_credentials(
        url,
        Credentials::new(username.clone(), password.to_string()),
    )?;
    client.login().await?;
    let roles = client.get_roles().await?;
    if remember_me {
        write_credentials(id, &username, &password)?;
    }
    let selected_role = roles
        .iter()
        .position(Role::is_student_role)
        .or_else(|| (!roles.is_empty()).then_some(0));
    let session = Arc::new(Mutex::new(NativeSession {
        client,
        roles,
        selected_role,
        session_conflict: false,
    }));
    let response = login_response(&session).await?;
    native_state.sessions.lock().await.insert(id, session);
    native_state.restore_attempts.lock().await.remove(&id);
    Ok(response)
}

fn write_credentials(id: Uuid, username: &str, password: &str) -> Result<(), NativeError> {
    let entry = Entry::new(KEYRING_SERVICE, &id.to_string())
        .map_err(|error| NativeError::CredentialStore(error.to_string()))?;
    let mut secret = Zeroizing::new(Vec::new());
    serde_json::to_writer(&mut *secret, &CredentialsToStore { username, password })
        .map_err(|_| NativeError::InvalidCredentials)?;
    let secret = std::str::from_utf8(&secret).map_err(|_| NativeError::InvalidCredentials)?;
    entry
        .set_password(secret)
        .map_err(|error| NativeError::CredentialStore(error.to_string()))
}

fn read_credentials(id: Uuid) -> Result<(String, Zeroizing<String>), NativeError> {
    let entry = Entry::new(KEYRING_SERVICE, &id.to_string())
        .map_err(|error| NativeError::CredentialStore(error.to_string()))?;
    let value = entry.get_password().map_err(|error| match error {
        KeyringError::NoEntry => NativeError::CredentialsMissing,
        other => NativeError::CredentialStore(other.to_string()),
    })?;
    let value = Zeroizing::new(value);
    let mut credentials: StoredCredentials =
        serde_json::from_str(&value).map_err(|_| NativeError::InvalidCredentials)?;
    Ok((
        credentials.username,
        Zeroizing::new(std::mem::take(&mut credentials.password)),
    ))
}

fn parse_account_id(id: &str) -> Result<Uuid, NativeError> {
    Uuid::parse_str(id).map_err(|_| NativeError::Account(AppError::InvalidAccountId))
}

async fn cached_session(state: &NativeState, id: Uuid) -> Option<Arc<Mutex<NativeSession>>> {
    state.sessions.lock().await.get(&id).cloned()
}

async fn account_login_lock(state: &NativeState, id: Uuid) -> Arc<Mutex<()>> {
    let mut locks = state.login_locks.lock().await;
    locks
        .entry(id)
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

async fn required_session(
    state: &NativeState,
    id: Uuid,
) -> Result<Arc<Mutex<NativeSession>>, NativeError> {
    cached_session(state, id)
        .await
        .ok_or(NativeError::CredentialsMissing)
}

async fn login_response(
    session: &Arc<Mutex<NativeSession>>,
) -> Result<NativeLoginResponse, NativeError> {
    let session = session.lock().await;
    Ok(response_for(&session))
}

fn response_for(session: &NativeSession) -> NativeLoginResponse {
    NativeLoginResponse {
        roles: session.roles.clone(),
        selected_role: session.selected_role,
    }
}

fn selected_role(session: &NativeSession) -> Option<Role> {
    session
        .selected_role
        .and_then(|index| session.roles.get(index))
        .cloned()
}

fn selected_user_id(session: &NativeSession) -> Option<String> {
    selected_role(session)
        .and_then(|role| role.user_id().map(str::to_owned))
        .or_else(|| session.client.user_id().map(str::to_owned))
}

fn check_session(session: &NativeSession) -> Result<(), NativeError> {
    if session.session_conflict {
        Err(NativeError::Wilma(WilmaError::SessionConflict))
    } else {
        Ok(())
    }
}

fn complete_request<T>(
    session: &mut NativeSession,
    result: Result<T, WilmaError>,
) -> Result<T, NativeError> {
    if matches!(result, Err(WilmaError::SessionConflict)) {
        session.session_conflict = true;
    }
    result.map_err(NativeError::Wilma)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembered_session_restore_retries_once_after_a_cooldown() {
        let now = tokio::time::Instant::now();
        let mut attempt = RestoreAttempt::default();

        assert_eq!(reserve_restore_attempt(&mut attempt, now), Some(1));
        attempt.retry_at = Some(now + RESTORE_RETRY_DELAY);
        assert_eq!(
            reserve_restore_attempt(&mut attempt, now + RESTORE_RETRY_DELAY / 2),
            None
        );
        assert_eq!(
            reserve_restore_attempt(&mut attempt, now + RESTORE_RETRY_DELAY),
            Some(2)
        );
        assert_eq!(
            reserve_restore_attempt(&mut attempt, now + RESTORE_RETRY_DELAY * 2),
            None
        );
    }

    #[test]
    fn parses_supported_attendance_range_inputs() {
        assert_eq!(
            parse_attendance_range(Some("fourWeeks".to_owned()), None, None, None)
                .expect("supported range"),
            AttendanceRange::FourWeeks
        );
        assert_eq!(
            parse_attendance_range(Some("period".to_owned()), Some(2), None, None)
                .expect("supported period"),
            AttendanceRange::Period(2)
        );
        assert_eq!(
            parse_attendance_range(
                Some("custom".to_owned()),
                None,
                Some("2026-09-01".to_owned()),
                Some("2026-10-01".to_owned())
            )
            .expect("valid custom range"),
            AttendanceRange::Custom {
                start: NaiveDate::from_ymd_opt(2026, 9, 1).expect("valid date"),
                end: NaiveDate::from_ymd_opt(2026, 10, 1).expect("valid date")
            }
        );
        assert!(parse_attendance_range(
            Some("custom".to_owned()),
            None,
            Some("2026-10-01".to_owned()),
            Some("2026-09-01".to_owned())
        )
        .is_err());
    }

    fn test_session() -> NativeSession {
        NativeSession {
            client: WilmaClient::with_credentials(
                "https://school.inschool.fi",
                Credentials::new("student".to_owned(), "test-password".to_owned()),
            )
            .expect("valid test Wilma URL"),
            roles: Vec::new(),
            selected_role: None,
            session_conflict: false,
        }
    }

    #[test]
    fn session_conflict_stops_following_native_requests() {
        let mut session = test_session();

        assert!(matches!(
            complete_request::<()>(&mut session, Err(WilmaError::SessionConflict)),
            Err(NativeError::Wilma(WilmaError::SessionConflict))
        ));
        assert!(matches!(
            check_session(&session),
            Err(NativeError::Wilma(WilmaError::SessionConflict))
        ));
    }

    #[test]
    fn other_request_errors_do_not_mark_the_session_conflicted() {
        let mut session = test_session();

        assert!(matches!(
            complete_request::<()>(&mut session, Err(WilmaError::AccessDenied)),
            Err(NativeError::Wilma(WilmaError::AccessDenied))
        ));
        assert!(check_session(&session).is_ok());
    }
}
