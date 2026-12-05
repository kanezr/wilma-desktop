use std::sync::Arc;
use std::time::Duration;

use chrono::{Datelike, NaiveDate, Utc};
use chrono_tz::Europe::Helsinki;
use regex::Regex;
use reqwest::{cookie::Jar, redirect::Policy, StatusCode};
use serde_json::Value;
use url::Url;
use zeroize::Zeroizing;

use crate::{
    attendance::{parse_attendance_html, AttendanceRange, AttendanceReport},
    bulletins::{parse_bulletin, parse_bulletin_list, Bulletin},
    error::WilmaError,
    models::{is_valid_user_id, Message, MessageFolder, MessageList, Role},
    overview::{parse_overview, Overview},
    schedule::{parse_schedule, WeekSchedule},
};

const MAX_RELOGIN_ATTEMPTS: usize = 2;
const REDIRECT_STATUSES: [StatusCode; 5] = [
    StatusCode::MOVED_PERMANENTLY,
    StatusCode::FOUND,
    StatusCode::SEE_OTHER,
    StatusCode::TEMPORARY_REDIRECT,
    StatusCode::PERMANENT_REDIRECT,
];

pub struct Credentials {
    username: String,
    password: Zeroizing<String>,
}

impl Credentials {
    pub fn new(username: String, password: String) -> Self {
        Self {
            username,
            password: Zeroizing::new(password),
        }
    }
}

pub struct WilmaClient {
    base_url: Url,
    http: reqwest::Client,
    credentials: Credentials,
    session_id: Option<Zeroizing<String>>,
    user_id: Option<String>,
}

impl WilmaClient {
    pub fn new(base_url: &str, username: String, password: String) -> Result<Self, WilmaError> {
        Self::with_credentials(base_url, Credentials::new(username, password))
    }

    pub fn with_credentials(base_url: &str, credentials: Credentials) -> Result<Self, WilmaError> {
        let mut base_url = Url::parse(base_url).map_err(|_| WilmaError::InvalidBaseUrl)?;
        if base_url.scheme() != "https"
            || base_url.host_str().is_none()
            || !base_url.username().is_empty()
            || base_url.password().is_some()
            || !matches!(base_url.path(), "" | "/")
            || base_url.query().is_some()
            || base_url.fragment().is_some()
        {
            return Err(WilmaError::InvalidBaseUrl);
        }
        base_url.set_path("/");
        Self::with_url(base_url, credentials)
    }

    fn with_url(base_url: Url, credentials: Credentials) -> Result<Self, WilmaError> {
        let cookie_jar = Arc::new(Jar::default());
        let http = reqwest::Client::builder()
            .cookie_provider(cookie_jar.clone())
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(WilmaError::Transport)?;

        Ok(Self {
            base_url,
            http,
            credentials,
            session_id: None,
            user_id: None,
        })
    }

    pub async fn login(&mut self) -> Result<(), WilmaError> {
        self.session_id = None;
        self.user_id = None;
        if self.credentials.username.trim().is_empty() || self.credentials.password.is_empty() {
            return Err(WilmaError::AuthenticationFailed);
        }
        let token_url = self.endpoint_url(None, "token")?;
        let token_response = self
            .http
            .get(token_url)
            .send()
            .await
            .map_err(WilmaError::Transport)?;
        tracing::debug!(
            status = token_response.status().as_u16(),
            "Wilma token response"
        );

        if token_response.status() != StatusCode::OK {
            if self.redirect_requires_sso(&token_response) {
                return Err(WilmaError::SsoRequired);
            }
            return Err(WilmaError::AuthenticationFailed);
        }

        let login_id = token_response
            .cookies()
            .find(|cookie| cookie.name() == "Wilma2LoginID")
            .map(|cookie| Zeroizing::new(cookie.value().to_owned()))
            .ok_or(WilmaError::SsoRequired)?;
        let login_url = self.endpoint_url(None, "login")?;
        let login_response = self
            .http
            .post(login_url)
            .form(&[
                ("Login", self.credentials.username.as_str()),
                ("Password", self.credentials.password.as_str()),
                ("SESSIONID", login_id.as_str()),
            ])
            .send()
            .await
            .map_err(WilmaError::Transport)?;
        tracing::debug!(
            status = login_response.status().as_u16(),
            "Wilma login response"
        );

        let status = login_response.status();
        let location = login_response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        if self.redirect_requires_sso(&login_response) {
            return Err(WilmaError::SsoRequired);
        }
        if !matches!(status, StatusCode::FOUND | StatusCode::SEE_OTHER) {
            return if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
                Err(WilmaError::AuthenticationFailed)
            } else {
                Err(WilmaError::UnexpectedLoginStatus(status.as_u16()))
            };
        }

        let session_id = login_response
            .cookies()
            .find(|cookie| cookie.name() == "Wilma2SID")
            .map(|cookie| Zeroizing::new(cookie.value().to_owned()))
            .ok_or(WilmaError::AuthenticationFailed)?;
        let location = location.ok_or(WilmaError::UnexpectedLoginResponse(
            "the redirect did not include a location",
        ))?;
        let target = self.resolve_location(&location)?;

        let user_id = if location.to_ascii_lowercase().contains("checkcookie")
            && extract_user_id(&location).is_none()
        {
            self.resolve_checkcookie(&target).await?
        } else {
            Some(
                extract_user_id(&location).ok_or(WilmaError::UnexpectedLoginResponse(
                    "the redirect did not identify an account",
                ))?,
            )
        };
        if user_id.as_deref().is_some_and(|id| !is_valid_user_id(id)) {
            return Err(WilmaError::UnexpectedLoginResponse(
                "the account identifier was invalid",
            ));
        }

        self.session_id = Some(session_id);
        self.user_id = user_id;
        Ok(())
    }

    pub fn user_id(&self) -> Option<&str> {
        self.user_id.as_deref()
    }

    pub async fn get_roles(&mut self) -> Result<Vec<Role>, WilmaError> {
        let response = self.get_json(None, "api/v1/accounts/me/roles").await?;
        parse_roles(response)
    }

    pub async fn get_students(&mut self) -> Result<Vec<Role>, WilmaError> {
        Ok(self
            .get_roles()
            .await?
            .into_iter()
            .filter(Role::is_student_role)
            .collect())
    }

    pub async fn get_messages(
        &mut self,
        folder: MessageFolder,
        user_id: Option<&str>,
    ) -> Result<MessageList, WilmaError> {
        let user_id = user_id.map(str::to_owned).or_else(|| self.user_id.clone());
        let response = self.get_json(user_id.as_deref(), folder.path()).await?;
        parse_message_list(response)
    }

    pub async fn get_printable_message(
        &mut self,
        message_id: u64,
        user_id: Option<&str>,
    ) -> Result<crate::PrintableMessage, WilmaError> {
        let html = crate::messages::fetch_printable_message(self, message_id, user_id).await?;
        crate::messages::parse_printable_message(&html)
    }

    pub(crate) async fn get_printable_message_response(
        &mut self,
        message_id: u64,
        user_id: Option<&str>,
    ) -> Result<reqwest::Response, WilmaError> {
        let user_id = user_id.map(str::to_owned).or_else(|| self.user_id.clone());
        let mut url = self.endpoint_url(user_id.as_deref(), &format!("messages/{message_id}"))?;
        url.query_pairs_mut().append_key_only("printable");
        self.get_response(url).await
    }

    pub async fn get_overview(&mut self, user_id: Option<&str>) -> Result<Overview, WilmaError> {
        let user_id = user_id.map(str::to_owned).or_else(|| self.user_id.clone());
        let response = self.get_json(user_id.as_deref(), "overview").await?;
        parse_overview(response)
    }

    pub async fn get_attendance(
        &mut self,
        range: AttendanceRange,
        user_id: Option<&str>,
    ) -> Result<AttendanceReport, WilmaError> {
        let query = range.query_params()?;
        let user_id = user_id.map(str::to_owned).or_else(|| self.user_id.clone());
        let html = if let Some(user_id) = user_id {
            self.get_text_with_query(Some(&user_id), "attendance/view", &query)
                .await?
        } else if matches!(
            range,
            AttendanceRange::SchoolYear | AttendanceRange::Period(-4)
        ) {
            self.get_text(None, "attendance/view").await?
        } else {
            self.get_text_with_query(None, "attendance/view", &query)
                .await?
        };
        parse_attendance_html(&html)
    }

    pub async fn get_schedule(
        &mut self,
        day: NaiveDate,
        user_id: Option<&str>,
    ) -> Result<WeekSchedule, WilmaError> {
        let account_user_id = user_id.map(str::to_owned).or_else(|| self.user_id.clone());
        let roles = self.get_roles().await?;
        let eligible_roles = || {
            roles.iter().filter(|role| {
                matches!(role.role_type.as_str(), "guardian" | "student")
                    && role.primus_id.is_some()
            })
        };
        let selected_role = account_user_id
            .as_deref()
            .and_then(|user_id| {
                roles
                    .iter()
                    .find(|role| role.user_id() == Some(user_id) && role.primus_id.is_some())
            })
            .or_else(|| {
                let mut candidates = eligible_roles();
                let first = candidates.next();
                if candidates.next().is_none() {
                    first
                } else {
                    None
                }
            })
            .ok_or(WilmaError::ScheduleRoleUnavailable)?;
        let primus_id = selected_role
            .primus_id
            .ok_or(WilmaError::ScheduleRoleUnavailable)?;
        let request_user_id = account_user_id
            .as_deref()
            .or_else(|| selected_role.user_id());
        self.fetch_schedule(day, request_user_id, primus_id).await
    }

    pub async fn get_schedule_for_student(
        &mut self,
        day: NaiveDate,
        student: &Role,
    ) -> Result<WeekSchedule, WilmaError> {
        if !student.is_student_role() {
            return Err(WilmaError::ScheduleRoleUnavailable);
        }
        let primus_id = student
            .primus_id
            .ok_or(WilmaError::ScheduleRoleUnavailable)?;
        let user_id = student
            .user_id()
            .map(str::to_owned)
            .or_else(|| self.user_id.clone());
        self.fetch_schedule(day, user_id.as_deref(), primus_id)
            .await
    }

    async fn fetch_schedule(
        &mut self,
        day: NaiveDate,
        user_id: Option<&str>,
        primus_id: u64,
    ) -> Result<WeekSchedule, WilmaError> {
        let trailing_slash = if user_id.is_none() { "/" } else { "" };
        let path = format!("schedule/export/students/{primus_id}{trailing_slash}");
        let query = [
            (
                "date",
                format!("{}.{}.{}", day.day(), day.month(), day.year()),
            ),
            ("getfullweek", "true".to_owned()),
        ];
        let response = self.get_json_with_query(user_id, &path, &query).await?;
        parse_schedule(response, day)
    }

    pub async fn get_bulletins(
        &mut self,
        user_id: Option<&str>,
    ) -> Result<Vec<Bulletin>, WilmaError> {
        let user_id = user_id.map(str::to_owned).or_else(|| self.user_id.clone());
        let html = self.get_text(user_id.as_deref(), "news").await?;
        parse_bulletin_list(&html, today_in_helsinki())
    }

    pub async fn get_bulletin(
        &mut self,
        news_id: u64,
        user_id: Option<&str>,
    ) -> Result<Bulletin, WilmaError> {
        let user_id = user_id.map(str::to_owned).or_else(|| self.user_id.clone());
        let path = if user_id.is_some() {
            format!("news/{news_id}")
        } else {
            format!("news/printable/{news_id}")
        };
        let html = self.get_text(user_id.as_deref(), &path).await?;
        parse_bulletin(&html, news_id, today_in_helsinki())
    }

    async fn get_json(&mut self, user_id: Option<&str>, path: &str) -> Result<Value, WilmaError> {
        let url = self.endpoint_url(user_id, path)?;
        let response = self.get_response(url).await?;
        response.json().await.map_err(WilmaError::ResponseRead)
    }

    async fn get_json_with_query(
        &mut self,
        user_id: Option<&str>,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<Value, WilmaError> {
        let mut url = self.endpoint_url(user_id, path)?;
        {
            let mut query_pairs = url.query_pairs_mut();
            for (key, value) in query {
                query_pairs.append_pair(key, value);
            }
        }
        let response = self.get_response(url).await?;
        response.json().await.map_err(WilmaError::ResponseRead)
    }

    async fn get_text(&mut self, user_id: Option<&str>, path: &str) -> Result<String, WilmaError> {
        let url = self.endpoint_url(user_id, path)?;
        let response = self.get_response(url).await?;
        response.text().await.map_err(WilmaError::ResponseRead)
    }

    async fn get_text_with_query(
        &mut self,
        user_id: Option<&str>,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<String, WilmaError> {
        let mut url = self.endpoint_url(user_id, path)?;
        {
            let mut query_pairs = url.query_pairs_mut();
            for (key, value) in query {
                query_pairs.append_pair(key, value);
            }
        }
        let response = self.get_response(url).await?;
        response.text().await.map_err(WilmaError::ResponseRead)
    }

    async fn get_response(&mut self, url: Url) -> Result<reqwest::Response, WilmaError> {
        let mut relogin_attempts = 0;

        loop {
            let session_id = self
                .session_id
                .as_deref()
                .ok_or(WilmaError::NotAuthenticated)?;
            let response = self
                .http
                .get(url.clone())
                .header("Wilma2SID", session_id.as_str())
                .send()
                .await
                .map_err(WilmaError::Transport)?;
            let status = response.status();
            tracing::debug!(status = status.as_u16(), "Wilma data response");

            if REDIRECT_STATUSES.contains(&status) && self.redirect_requires_sso(&response) {
                return Err(WilmaError::SsoRequired);
            }
            if status == StatusCode::FORBIDDEN {
                if response_has_common_forbidden_error(response).await {
                    return Err(WilmaError::AccessDenied);
                }
                if relogin_attempts == MAX_RELOGIN_ATTEMPTS {
                    return Err(WilmaError::SessionConflict);
                }
                relogin_attempts += 1;
                self.login().await?;
                continue;
            }
            if self.is_expired_session_response(&response) {
                if relogin_attempts == MAX_RELOGIN_ATTEMPTS {
                    return Err(WilmaError::SessionConflict);
                }
                relogin_attempts += 1;
                self.login().await?;
                continue;
            }

            if REDIRECT_STATUSES.contains(&status) {
                return Err(WilmaError::UnexpectedResponse);
            }
            if !status.is_success() {
                return Err(WilmaError::HttpStatus(status.as_u16()));
            }

            return Ok(response);
        }
    }

    fn endpoint_url(&self, user_id: Option<&str>, path: &str) -> Result<Url, WilmaError> {
        let mut url = self.base_url.clone();
        let trailing_slash = path.ends_with('/');
        {
            let mut segments = url
                .path_segments_mut()
                .map_err(|_| WilmaError::InvalidBaseUrl)?;
            segments.pop_if_empty();
            if let Some(user_id) = user_id {
                if !is_valid_user_id(user_id) {
                    return Err(WilmaError::InvalidUserId);
                }
                segments.push(user_id);
            }
            for segment in path.split('/').filter(|segment| !segment.is_empty()) {
                segments.push(segment);
            }
            if trailing_slash {
                segments.push("");
            }
        }
        Ok(url)
    }

    fn resolve_location(&self, location: &str) -> Result<Url, WilmaError> {
        let target = self
            .base_url
            .join(location)
            .map_err(|_| WilmaError::UnexpectedLoginResponse("the redirect target was invalid"))?;
        if target.origin() != self.base_url.origin() {
            return Err(WilmaError::SsoRequired);
        }
        Ok(target)
    }

    async fn resolve_checkcookie(&self, target: &Url) -> Result<Option<String>, WilmaError> {
        let response = self
            .http
            .get(target.clone())
            .send()
            .await
            .map_err(WilmaError::Transport)?;
        if REDIRECT_STATUSES.contains(&response.status()) {
            let location = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|value| value.to_str().ok())
                .ok_or(WilmaError::UnexpectedLoginResponse(
                    "the checkcookie response did not include a location",
                ))?;
            let next = self.resolve_location(location)?;
            if let Some(user_id) = extract_user_id(next.as_str()) {
                return Ok(Some(user_id));
            }
            if next.path() != "/" {
                return Err(WilmaError::UnexpectedLoginResponse(
                    "the checkcookie redirect did not identify an account",
                ));
            }
        } else if !response.status().is_success() {
            return Err(WilmaError::UnexpectedLoginResponse(
                "the checkcookie endpoint returned an unexpected status",
            ));
        }

        let response = self
            .http
            .get(self.base_url.clone())
            .send()
            .await
            .map_err(WilmaError::Transport)?;
        if self.redirect_requires_sso(&response) {
            return Err(WilmaError::SsoRequired);
        }
        if !response.status().is_success() {
            return Err(WilmaError::UnexpectedLoginResponse(
                "the Wilma home page returned an unexpected status",
            ));
        }
        let html = response.text().await.map_err(WilmaError::ResponseRead)?;
        Ok(extract_user_id_from_home_page(&html))
    }

    fn redirect_requires_sso(&self, response: &reqwest::Response) -> bool {
        let Some(location) = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok())
        else {
            return false;
        };
        self.base_url
            .join(location)
            .map(|target| target.origin() != self.base_url.origin())
            .unwrap_or(false)
    }

    fn is_expired_session_response(&self, response: &reqwest::Response) -> bool {
        let status = response.status();
        if status == StatusCode::UNAUTHORIZED {
            return true;
        }
        if !REDIRECT_STATUSES.contains(&status) {
            return false;
        }
        let location = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_ascii_lowercase();
        location.contains("sessionexpired")
            || location.contains("invalidsession")
            || location
                .split(['?', '#'])
                .next()
                .unwrap_or_default()
                .trim_end_matches('/')
                .ends_with("/login")
    }

    #[cfg(test)]
    fn new_for_test(base_url: &str, username: &str, password: &str) -> Self {
        Self::with_url(
            Url::parse(base_url).expect("test URL is valid"),
            Credentials::new(username.to_owned(), password.to_owned()),
        )
        .expect("test HTTP client builds")
    }
}

fn today_in_helsinki() -> NaiveDate {
    Utc::now().with_timezone(&Helsinki).date_naive()
}

async fn response_has_common_forbidden_error(response: reqwest::Response) -> bool {
    response
        .json::<Value>()
        .await
        .ok()
        .and_then(|body| body.get("error").cloned())
        .and_then(|error| error.get("id").cloned())
        .and_then(|id| id.as_str().map(str::to_owned))
        .is_some_and(|id| id == "common-403")
}

fn parse_roles(response: Value) -> Result<Vec<Role>, WilmaError> {
    let roles = response
        .get("payload")
        .and_then(Value::as_array)
        .ok_or(WilmaError::UnexpectedResponse)?;
    roles
        .iter()
        .cloned()
        .map(serde_json::from_value)
        .collect::<Result<Vec<Role>, _>>()
        .map_err(WilmaError::Json)
}

fn parse_message_list(response: Value) -> Result<MessageList, WilmaError> {
    let values = response
        .get("Messages")
        .and_then(Value::as_array)
        .ok_or(WilmaError::UnexpectedResponse)?;
    let mut result = MessageList::default();
    for value in values {
        match serde_json::from_value::<Message>(value.clone()) {
            Ok(message) => result.messages.push(message),
            Err(_) => result.skipped_invalid_items += 1,
        }
    }
    Ok(result)
}

fn extract_user_id(value: &str) -> Option<String> {
    let pattern = Regex::new(r"!([\w\d]+)").ok()?;
    let user_id = pattern.find(value)?.as_str();
    is_valid_user_id(user_id).then(|| user_id.to_owned())
}

fn extract_user_id_from_home_page(html: &str) -> Option<String> {
    let patterns = [
        r#"["'/](![\w\d]+)["'/]"#,
        r#"user[Ii]d["']?\s*[:=]\s*["']?(![\w\d]+)"#,
    ];
    for pattern in patterns {
        let regex = Regex::new(pattern).ok()?;
        if let Some(captures) = regex.captures(html) {
            let user_id = captures.get(1)?.as_str();
            if is_valid_user_id(user_id) {
                return Some(user_id.to_owned());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;
    use reqwest::StatusCode;
    use serde_json::Value;
    use wiremock::{
        matchers::{body_string_contains, header, header_regex, method, path, query_param},
        Mock, MockServer, ResponseTemplate,
    };

    use super::{parse_message_list, parse_roles, WilmaClient};
    use crate::{AttendanceRange, MessageFolder, WilmaError};

    fn fixture_value(contents: &str) -> Value {
        serde_json::from_str(contents).expect("fixture JSON is valid")
    }

    #[test]
    fn parses_roles_and_filters_student_roles() {
        let roles = parse_roles(fixture_value(include_str!("../tests/fixtures/roles.json")))
            .expect("roles fixture parses");

        assert_eq!(roles.len(), 3);
        assert_eq!(roles[1].user_id(), Some("!12345"));
        assert_eq!(roles[1].primus_id, Some(345));
        assert_eq!(roles[1].schools[0].caption, "Example School");
        assert!(roles[1].is_student_role());
        assert!(!roles[0].is_student_role());
        assert!(!roles[2].is_student_role());
    }

    #[test]
    fn recognizes_slugless_student_roles() {
        let roles = parse_roles(fixture_value(include_str!(
            "../tests/fixtures/roles_without_slug.json"
        )))
        .expect("slugless roles fixture parses");

        assert_eq!(roles.len(), 1);
        assert!(roles[0].is_student_role());
        assert_eq!(roles[0].user_id(), None);
        assert_eq!(roles[0].primus_id, Some(12345));
    }

    #[test]
    fn parses_message_metadata_without_fetching_contents() {
        let list = parse_message_list(fixture_value(include_str!(
            "../tests/fixtures/messages_inbox.json"
        )))
        .expect("messages fixture parses");

        assert_eq!(list.messages.len(), 2);
        assert_eq!(list.skipped_invalid_items, 1);
        assert_eq!(list.messages[0].id, 1);
        assert_eq!(list.messages[0].subject, "Fixture subject");
        assert!(list.messages[0].is_unread());
        assert_eq!(
            list.messages[0].timestamp,
            Some(
                NaiveDate::from_ymd_opt(2025, 4, 16)
                    .expect("valid date")
                    .and_hms_opt(13, 31, 0)
                    .expect("valid time")
            )
        );
        assert_eq!(
            list.messages[0]
                .timestamp_in_helsinki()
                .expect("unambiguous Finnish local time")
                .to_rfc3339(),
            "2025-04-16T13:31:00+03:00"
        );
        assert!(!list.messages[1].is_unread());
    }

    #[test]
    fn missing_and_malformed_optional_timestamps_are_tolerated() {
        let response = serde_json::json!({
            "Messages": [
                {"Id": 1, "TimeStamp": "not a timestamp"},
                {"Id": 2}
            ]
        });
        let list = parse_message_list(response).expect("optional fields are tolerant");
        assert_eq!(list.messages[0].timestamp, None);
        assert_eq!(list.messages[1].timestamp, None);
    }

    #[test]
    fn ambiguous_daylight_saving_timestamps_are_not_guessed() {
        let response = serde_json::json!({
            "Messages": [{"Id": 1, "TimeStamp": "2025-10-26 03:30"}]
        });
        let list = parse_message_list(response).expect("message parses");
        assert_eq!(list.messages[0].timestamp_in_helsinki(), None);
    }

    #[test]
    fn maps_all_supported_message_folders_to_verified_paths() {
        assert_eq!(MessageFolder::Inbox.path(), "messages/list");
        assert_eq!(MessageFolder::Archive.path(), "messages/list/archive");
        assert_eq!(MessageFolder::Outbox.path(), "messages/list/outbox");
        assert_eq!(MessageFolder::Drafts.path(), "messages/list/drafts");
        assert_eq!(
            MessageFolder::Appointments.path(),
            "messages/list/appointments"
        );
    }

    #[test]
    fn rejects_non_https_or_credential_bearing_base_urls() {
        assert!(matches!(
            WilmaClient::new("http://school.inschool.fi", "user".into(), "pass".into()),
            Err(WilmaError::InvalidBaseUrl)
        ));
        assert!(matches!(
            WilmaClient::new(
                "https://user:pass@school.inschool.fi",
                "user".into(),
                "pass".into()
            ),
            Err(WilmaError::InvalidBaseUrl)
        ));
        assert!(matches!(
            WilmaClient::new(
                "https://school.inschool.fi/some/path",
                "user".into(),
                "pass".into()
            ),
            Err(WilmaError::InvalidBaseUrl)
        ));
    }

    #[tokio::test]
    async fn logs_in_and_reads_roles_and_message_lists_from_local_server() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("Set-Cookie", "Wilma2LoginID=login-id; Path=/"),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/!12345/attendance/view"))
            .and(query_param("range", "-4"))
            .and(header("Wilma2SID", "session-id"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string(include_str!("../tests/fixtures/attendance.html")),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/login"))
            .and(body_string_contains("Login=fixture-user"))
            .and(body_string_contains("Password=fixture-pass"))
            .and(body_string_contains("SESSIONID=login-id"))
            .respond_with(
                ResponseTemplate::new(303)
                    .insert_header("Location", "/!12345/index")
                    .insert_header("Set-Cookie", "Wilma2SID=session-id; Path=/"),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/accounts/me/roles"))
            .and(header("Wilma2SID", "session-id"))
            .and(header_regex("cookie", r"(^|; )Wilma2SID=session-id(;|$)"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(
                include_str!("../tests/fixtures/roles.json"),
                "application/json",
            ))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/!12345/messages/list"))
            .and(header("Wilma2SID", "session-id"))
            .and(header_regex("cookie", r"(^|; )Wilma2SID=session-id(;|$)"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(
                include_str!("../tests/fixtures/messages_inbox.json"),
                "application/json",
            ))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/!12345/overview"))
            .and(header("Wilma2SID", "session-id"))
            .and(header_regex("cookie", r"(^|; )Wilma2SID=session-id(;|$)"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(
                include_str!("../tests/fixtures/overview.json"),
                "application/json",
            ))
            .expect(1)
            .mount(&server)
            .await;

        let mut client = WilmaClient::new_for_test(&server.uri(), "fixture-user", "fixture-pass");
        client.login().await.expect("fixture login succeeds");
        assert_eq!(client.user_id(), Some("!12345"));
        assert_eq!(client.get_students().await.expect("roles load").len(), 1);

        let list = client
            .get_messages(MessageFolder::Inbox, None)
            .await
            .expect("message list loads");
        assert_eq!(list.messages.len(), 2);
        assert_eq!(list.skipped_invalid_items, 1);
        let overview = client.get_overview(None).await.expect("overview loads");
        assert_eq!(overview.courses.len(), 2);
        assert_eq!(overview.exams.len(), 3);
        let attendance = client
            .get_attendance(AttendanceRange::default(), None)
            .await
            .expect("attendance loads");
        assert_eq!(attendance.marks.len(), 3);
        server.verify().await;
    }

    #[tokio::test]
    async fn resolves_checkcookie_login_redirect_without_leaving_origin() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("Set-Cookie", "Wilma2LoginID=login-id; Path=/"),
            )
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/login"))
            .respond_with(
                ResponseTemplate::new(302)
                    .insert_header("Location", "/?checkcookie")
                    .insert_header("Set-Cookie", "Wilma2SID=session-id; Path=/"),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(ResponseTemplate::new(302).insert_header("Location", "/"))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string(r#"<script>var userUrl = "/!24680/messages";</script>"#),
            )
            .mount(&server)
            .await;

        let mut client = WilmaClient::new_for_test(&server.uri(), "fixture-user", "fixture-pass");
        client.login().await.expect("checkcookie login succeeds");
        assert_eq!(client.user_id(), Some("!24680"));
    }

    #[tokio::test]
    async fn loads_root_message_list_when_student_role_has_no_slug() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("Set-Cookie", "Wilma2LoginID=login-id; Path=/"),
            )
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/login"))
            .respond_with(
                ResponseTemplate::new(302)
                    .insert_header("Location", "/?checkcookie")
                    .insert_header("Set-Cookie", "Wilma2SID=session-id; Path=/"),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(ResponseTemplate::new(302).insert_header("Location", "/"))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(ResponseTemplate::new(200).set_body_string("<html>Wilma</html>"))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/accounts/me/roles"))
            .and(header("Wilma2SID", "session-id"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(
                include_str!("../tests/fixtures/roles_without_slug.json"),
                "application/json",
            ))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/messages/list"))
            .and(header("Wilma2SID", "session-id"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(
                include_str!("../tests/fixtures/messages_inbox.json"),
                "application/json",
            ))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/overview"))
            .and(header("Wilma2SID", "session-id"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(
                include_str!("../tests/fixtures/overview.json"),
                "application/json",
            ))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/attendance/view"))
            .and(header("Wilma2SID", "session-id"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string(include_str!("../tests/fixtures/attendance.html")),
            )
            .expect(6)
            .mount(&server)
            .await;

        let mut client = WilmaClient::new_for_test(&server.uri(), "fixture-user", "fixture-pass");
        client.login().await.expect("cookie-based login succeeds");
        assert_eq!(client.user_id(), None);
        let roles = client
            .get_roles()
            .await
            .expect("roles are available without a homepage account ID");
        assert_eq!(roles.len(), 1);
        assert!(roles[0].is_student_role());
        let overview = client
            .get_overview(None)
            .await
            .expect("root-level overview route is available without an account URL ID");
        assert_eq!(overview.courses.len(), 2);
        assert_eq!(overview.exams.len(), 3);
        let attendance = client
            .get_attendance(AttendanceRange::default(), None)
            .await
            .expect("observed root-level attendance route loads");
        assert_eq!(attendance.marks.len(), 3);
        for range in [
            AttendanceRange::FourWeeks,
            AttendanceRange::Autumn,
            AttendanceRange::Spring,
            AttendanceRange::Period(2),
            AttendanceRange::Custom {
                start: NaiveDate::from_ymd_opt(2026, 9, 1).expect("valid start date"),
                end: NaiveDate::from_ymd_opt(2026, 10, 1).expect("valid end date"),
            },
        ] {
            let attendance = client
                .get_attendance(range, None)
                .await
                .expect("root-level attendance route supports filtered ranges");
            assert_eq!(attendance.marks.len(), 3);
        }
        let list = client
            .get_messages(MessageFolder::Inbox, None)
            .await
            .expect("root-level message list loads");
        assert_eq!(list.messages.len(), 2);
        server.verify().await;
    }

    #[tokio::test]
    async fn refuses_external_sso_redirects_without_following_them() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("Set-Cookie", "Wilma2LoginID=login-id; Path=/"),
            )
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/login"))
            .respond_with(
                ResponseTemplate::new(302)
                    .insert_header("Location", "https://login.example.test/sso"),
            )
            .expect(1)
            .mount(&server)
            .await;

        let mut client = WilmaClient::new_for_test(&server.uri(), "fixture-user", "fixture-pass");
        assert!(matches!(client.login().await, Err(WilmaError::SsoRequired)));
        server.verify().await;
    }

    #[tokio::test]
    async fn reports_unsupported_login_status_without_exposing_response_content() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("Set-Cookie", "Wilma2LoginID=login-id; Path=/"),
            )
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/login"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string("private response body that must not appear in errors"),
            )
            .expect(1)
            .mount(&server)
            .await;

        let mut client = WilmaClient::new_for_test(&server.uri(), "fixture-user", "fixture-pass");
        assert!(matches!(
            client.login().await,
            Err(WilmaError::UnexpectedLoginStatus(200))
        ));
        server.verify().await;
    }

    #[tokio::test]
    async fn stops_after_two_relogin_attempts_on_continued_expiry() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("Set-Cookie", "Wilma2LoginID=login-id; Path=/"),
            )
            .expect(3)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/login"))
            .respond_with(
                ResponseTemplate::new(303)
                    .insert_header("Location", "/!12345/index")
                    .insert_header("Set-Cookie", "Wilma2SID=session-id; Path=/"),
            )
            .expect(3)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/!12345/messages/list"))
            .respond_with(ResponseTemplate::new(StatusCode::UNAUTHORIZED))
            .expect(3)
            .mount(&server)
            .await;

        let mut client = WilmaClient::new_for_test(&server.uri(), "fixture-user", "fixture-pass");
        client
            .login()
            .await
            .expect("initial fixture login succeeds");
        assert!(matches!(
            client.get_messages(MessageFolder::Inbox, None).await,
            Err(WilmaError::SessionConflict)
        ));
        server.verify().await;
    }

    #[tokio::test]
    async fn returns_access_denied_without_relogging_on_common_forbidden_error() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("Set-Cookie", "Wilma2LoginID=login-id; Path=/"),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/login"))
            .respond_with(
                ResponseTemplate::new(303)
                    .insert_header("Location", "/!12345/index")
                    .insert_header("Set-Cookie", "Wilma2SID=session-id; Path=/"),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/!12345/messages/list"))
            .respond_with(
                ResponseTemplate::new(StatusCode::FORBIDDEN)
                    .set_body_json(serde_json::json!({"error": {"id": "common-403"}})),
            )
            .expect(1)
            .mount(&server)
            .await;

        let mut client = WilmaClient::new_for_test(&server.uri(), "fixture-user", "fixture-pass");
        client.login().await.expect("fixture login succeeds");
        assert!(matches!(
            client.get_messages(MessageFolder::Inbox, None).await,
            Err(WilmaError::AccessDenied)
        ));
        server.verify().await;
    }

    #[tokio::test]
    async fn rejects_external_redirects_from_data_endpoints_as_sso() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("Set-Cookie", "Wilma2LoginID=login-id; Path=/"),
            )
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/login"))
            .respond_with(
                ResponseTemplate::new(303)
                    .insert_header("Location", "/!12345/index")
                    .insert_header("Set-Cookie", "Wilma2SID=session-id; Path=/"),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/!12345/messages/list"))
            .respond_with(
                ResponseTemplate::new(302)
                    .insert_header("Location", "https://login.example.test/sso"),
            )
            .mount(&server)
            .await;

        let mut client = WilmaClient::new_for_test(&server.uri(), "fixture-user", "fixture-pass");
        client.login().await.expect("fixture login succeeds");
        assert!(matches!(
            client.get_messages(MessageFolder::Inbox, None).await,
            Err(WilmaError::SsoRequired)
        ));
    }

    #[test]
    fn malformed_roles_and_message_envelopes_return_typed_errors() {
        assert!(matches!(
            parse_roles(serde_json::json!({"payload": "invalid"})),
            Err(WilmaError::UnexpectedResponse)
        ));
        assert!(matches!(
            parse_message_list(serde_json::json!({"Messages": null})),
            Err(WilmaError::UnexpectedResponse)
        ));
    }

    #[test]
    fn archive_fixture_is_sanitized_and_parsed() {
        let list = parse_message_list(fixture_value(include_str!(
            "../tests/fixtures/messages_archive.json"
        )))
        .expect("archive fixture parses");
        assert_eq!(list.messages[0].id, 31);
        assert_eq!(list.messages[0].folder, "Archive");
        assert!(list.messages[0].is_unread());
        assert_eq!(
            list.messages[0].timestamp,
            NaiveDate::from_ymd_opt(2025, 3, 1)
                .expect("valid date")
                .and_hms_opt(9, 0, 0)
        );
    }

    #[tokio::test]
    async fn loads_schedule_and_bulletins_using_verified_account_routes() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("Set-Cookie", "Wilma2LoginID=login-id; Path=/"),
            )
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/login"))
            .and(body_string_contains("Login=fixture-user"))
            .respond_with(
                ResponseTemplate::new(303)
                    .insert_header("Location", "/!12345/index")
                    .insert_header("Set-Cookie", "Wilma2SID=session-id; Path=/"),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/accounts/me/roles"))
            .and(header("Wilma2SID", "session-id"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(
                include_str!("../tests/fixtures/roles.json"),
                "application/json",
            ))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/!12345/schedule/export/students/345"))
            .and(query_param("date", "4.11.2026"))
            .and(query_param("getfullweek", "true"))
            .and(header("Wilma2SID", "session-id"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(
                include_str!("../tests/fixtures/schedule_week.json"),
                "application/json",
            ))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/!12345/news"))
            .and(header("Wilma2SID", "session-id"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(
                include_str!("../tests/fixtures/bulletins_list.html"),
                "text/html",
            ))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/!12345/news/300"))
            .and(header("Wilma2SID", "session-id"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(
                include_str!("../tests/fixtures/bulletin_detail.html"),
                "text/html",
            ))
            .expect(1)
            .mount(&server)
            .await;

        let mut client = WilmaClient::new_for_test(&server.uri(), "fixture-user", "fixture-pass");
        client.login().await.expect("fixture login succeeds");
        let schedule = client
            .get_schedule(
                NaiveDate::from_ymd_opt(2026, 11, 4).expect("valid date"),
                None,
            )
            .await
            .expect("schedule loads");
        assert_eq!(schedule.lessons.len(), 1);
        assert_eq!(schedule.terms.len(), 1);

        let bulletins = client
            .get_bulletins(None)
            .await
            .expect("bulletin list loads");
        assert_eq!(bulletins.len(), 4);
        assert!(bulletins.iter().all(|bulletin| bulletin.content.is_none()));
        let detail = client
            .get_bulletin(300, None)
            .await
            .expect("explicit bulletin detail loads");
        assert_eq!(
            detail.content.as_deref(),
            Some("**Lead paragraph**\n\nWelcome to the *concert*.")
        );
        server.verify().await;
    }

    #[tokio::test]
    async fn slugless_accounts_use_observed_schedule_and_news_routes() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("Set-Cookie", "Wilma2LoginID=login-id; Path=/"),
            )
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/login"))
            .respond_with(
                ResponseTemplate::new(302)
                    .insert_header("Location", "/?checkcookie")
                    .insert_header("Set-Cookie", "Wilma2SID=session-id; Path=/"),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(ResponseTemplate::new(200).set_body_string("<html></html>"))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/accounts/me/roles"))
            .and(header("Wilma2SID", "session-id"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(
                include_str!("../tests/fixtures/roles_without_slug.json"),
                "application/json",
            ))
            .expect(2)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/schedule/export/students/12345/"))
            .and(query_param("date", "4.11.2026"))
            .and(query_param("getfullweek", "true"))
            .and(header("Wilma2SID", "session-id"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(
                include_str!("../tests/fixtures/schedule_week.json"),
                "application/json",
            ))
            .expect(2)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/news"))
            .and(header("Wilma2SID", "session-id"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(
                include_str!("../tests/fixtures/bulletins_list.html"),
                "text/html",
            ))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/news/printable/300"))
            .and(header("Wilma2SID", "session-id"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(
                include_str!("../tests/fixtures/bulletin_detail.html"),
                "text/html",
            ))
            .expect(1)
            .mount(&server)
            .await;

        let mut client = WilmaClient::new_for_test(&server.uri(), "fixture-user", "fixture-pass");
        client.login().await.expect("fixture login succeeds");
        let roles = client.get_roles().await.expect("student role loads");
        let schedule = client
            .get_schedule_for_student(
                NaiveDate::from_ymd_opt(2026, 11, 4).expect("valid date"),
                &roles[0],
            )
            .await
            .expect("observed slugless schedule route loads for selected role");
        assert_eq!(schedule.lessons.len(), 1);
        assert_eq!(schedule.terms.len(), 1);

        let schedule = client
            .get_schedule(
                NaiveDate::from_ymd_opt(2026, 11, 4).expect("valid date"),
                None,
            )
            .await
            .expect("observed slugless schedule route loads");
        assert_eq!(schedule.lessons.len(), 1);
        assert_eq!(schedule.terms.len(), 1);

        let bulletins = client
            .get_bulletins(None)
            .await
            .expect("root-level bulletin list loads with the authenticated session");
        assert_eq!(bulletins.len(), 4);
        assert!(bulletins.iter().all(|bulletin| bulletin.content.is_none()));
        let detail = client
            .get_bulletin(300, None)
            .await
            .expect("root-level printable bulletin loads");
        assert_eq!(
            detail.content.as_deref(),
            Some("**Lead paragraph**\n\nWelcome to the *concert*.")
        );
        server.verify().await;
    }

    #[tokio::test]
    async fn fetches_printable_message_through_the_authenticated_school_session() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("Set-Cookie", "Wilma2LoginID=login-id; Path=/"),
            )
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/login"))
            .respond_with(
                ResponseTemplate::new(302)
                    .insert_header("Location", "/!12345/index")
                    .insert_header("Set-Cookie", "Wilma2SID=session-id; Path=/"),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/!12345/messages/42"))
            .and(query_param("printable", ""))
            .and(header("Wilma2SID", "session-id"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                "<html><body><h1>Subject</h1><table><tr><th>From:</th><td>Teacher</td></tr></table><p>Body</p></body></html>",
            ))
            .expect(1)
            .mount(&server)
            .await;

        let mut client = WilmaClient::new_for_test(&server.uri(), "fixture-user", "fixture-pass");
        client.login().await.expect("fixture login succeeds");
        let message = client
            .get_printable_message(42, None)
            .await
            .expect("printable message loads through authenticated client");

        assert_eq!(message.subject, "Subject");
        assert_eq!(message.sender.as_deref(), Some("Teacher"));
        assert!(message.markdown.contains("Body"));
        server.verify().await;
    }

    #[tokio::test]
    async fn fetches_printable_message_without_a_resolved_user_id() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("Set-Cookie", "Wilma2LoginID=login-id; Path=/"),
            )
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/login"))
            .respond_with(
                ResponseTemplate::new(302)
                    .insert_header("Location", "/!12345/index")
                    .insert_header("Set-Cookie", "Wilma2SID=session-id; Path=/"),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/messages/42"))
            .and(query_param("printable", ""))
            .and(header("Wilma2SID", "session-id"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                "<html><body><h1>Subject</h1><table><tr><th>From:</th><td>Teacher</td></tr></table><p>Body</p></body></html>",
            ))
            .expect(1)
            .mount(&server)
            .await;

        let mut client = WilmaClient::new_for_test(&server.uri(), "fixture-user", "fixture-pass");
        client.login().await.expect("fixture login succeeds");
        client.user_id = None;
        let message = client
            .get_printable_message(42, None)
            .await
            .expect("root-level printable message loads through authenticated client");

        assert_eq!(message.subject, "Subject");
        assert!(message.markdown.contains("Body"));
        server.verify().await;
    }
}
