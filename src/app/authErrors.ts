export type AuthErrorCode =
  | "wrongCredentials"
  | "networkFailure"
  | "sessionConflict"
  | "unsupportedLogin"
  | "keyringFailure"
  | "serviceFailure"
  | "unexpectedLoginFailure"
  | "requiredLoginFields"
  | "desktopRequired"
  | "accountSaveFailure"
  | "credentialsMissing";

export function classifyAuthError(error: unknown): AuthErrorCode {
  const message =
    error instanceof Error ? error.message : String(error);
  const normalized = message.toLowerCase();

  if (normalized.includes("single sign-on") || normalized.includes("sso")) {
    return "unsupportedLogin";
  }
  if (
    normalized.includes("rejected the login") ||
    normalized.includes("authentication failed")
  ) {
    return "wrongCredentials";
  }
  if (
    normalized.includes("session could not be restored") ||
    normalized.includes("session conflict")
  ) {
    return "sessionConflict";
  }
  if (
    normalized.includes("credential manager") ||
    normalized.includes("credential store")
  ) {
    return "keyringFailure";
  }
  if (normalized.includes("no native sign-in is saved")) {
    return "credentialsMissing";
  }
  if (
    normalized.includes("request failed") ||
    normalized.includes("connection") ||
    normalized.includes("transport") ||
    normalized.includes("timed out") ||
    normalized.includes("check your connection") ||
    normalized.includes("http status")
  ) {
    return "networkFailure";
  }
  if (normalized.includes("unexpected response")) {
    return "serviceFailure";
  }
  return "unexpectedLoginFailure";
}
