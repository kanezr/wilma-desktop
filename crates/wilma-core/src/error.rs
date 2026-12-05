use thiserror::Error;

#[derive(Debug, Error)]
pub enum WilmaError {
    #[error("Enter a valid HTTPS Wilma base URL without credentials, a path, query, or fragment.")]
    InvalidBaseUrl,
    #[error("This school requires single sign-on, which this app cannot use.")]
    SsoRequired,
    #[error("Wilma rejected the login. Check the username and password.")]
    AuthenticationFailed,
    #[error("Wilma returned HTTP status {0} after login; a 302 or 303 redirect was expected.")]
    UnexpectedLoginStatus(u16),
    #[error("The Wilma login response was not supported: {0}.")]
    UnexpectedLoginResponse(&'static str),
    #[error("Wilma session could not be restored after two login attempts.")]
    SessionConflict,
    #[error("Wilma denied access to this resource.")]
    AccessDenied,
    #[error("Wilma returned an unexpected response.")]
    UnexpectedResponse,
    #[error("Wilma message content is larger than the supported size limit.")]
    MessageTooLarge,
    #[error("Wilma message content was not valid UTF-8.")]
    InvalidMessageEncoding,
    #[error("The printable message page has an unsupported structure.")]
    UnsupportedPrintableMessage,
    #[error("The printable announcement page has an unsupported structure.")]
    UnsupportedPrintableBulletin,
    #[error("Wilma returned HTTP status {0}.")]
    HttpStatus(u16),
    #[error("The Wilma request failed. Check your connection and try again.")]
    Transport(#[source] reqwest::Error),
    #[error("The Wilma response could not be read.")]
    ResponseRead(#[source] reqwest::Error),
    #[error("The Wilma response was not valid JSON.")]
    Json(#[source] serde_json::Error),
    #[error("Wilma returned an invalid session cookie.")]
    InvalidSessionCookie,
    #[error("The selected Wilma role has an invalid user identifier.")]
    InvalidUserId,
    #[error("Wilma did not provide a usable account identifier for this endpoint.")]
    AccountIdentifierUnavailable,
    #[error("No student role with a Primus ID matches the selected Wilma account.")]
    ScheduleRoleUnavailable,
    #[error("The requested schedule week is outside the supported calendar range.")]
    InvalidScheduleDate,
    #[error("The attendance date range is invalid.")]
    InvalidAttendanceRange,
    #[error("This attendance date range is not supported by the observed root-level route.")]
    UnsupportedAttendanceRange,
    #[error("The Wilma HTML parser could not initialize.")]
    HtmlParser,
    #[error("This Wilma client is not logged in.")]
    NotAuthenticated,
}
