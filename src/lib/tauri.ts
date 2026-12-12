import { invoke, isTauri } from "@tauri-apps/api/core";

export type Language = "en" | "fi" | "sv";

export interface WilmaAccount {
  id: string;
  label: string;
  url: string;
}

export interface AccountsResponse {
  accounts: WilmaAccount[];
  activeId: string | null;
  language: Language;
  noticeAcknowledged: boolean;
}

export interface TrayQuickLookLesson {
  start: string;
  end: string;
  subject: string;
  rooms: string[];
}

export interface TrayPopupAccount {
  id: string;
  label: string;
}

export interface TrayPopupData {
  language: Language;
  accounts: TrayPopupAccount[];
  activeId: string | null;
  online: boolean;
  expiredAccountIds: string[];
  lessons: TrayQuickLookLesson[] | null;
  unreadCount: number | null;
  notificationsPaused: boolean;
  minimizeToTray: boolean;
}

export type TrayPopupAction =
  | { type: "close" }
  | { type: "open" }
  | { type: "quit" }
  | { type: "selectAccount"; accountId: string }
  | { type: "toggleNotifications" }
  | { type: "toggleMinimizeToTray" };

export interface NotificationAccountSetting {
  id: string;
  label: string;
  enabled: boolean;
}

export interface NotificationSettings {
  messagesEnabled: boolean;
  minimizeToTray: boolean;
  startWithWindows: boolean;
  quietHoursEnabled: boolean;
  quietHoursStart: string;
  quietHoursEnd: string;
  paused: boolean;
  accounts: NotificationAccountSetting[];
}

export interface NotificationSettingsInput {
  messagesEnabled: boolean;
  minimizeToTray: boolean;
  startWithWindows: boolean;
  quietHoursEnabled: boolean;
  quietHoursStart: string;
  quietHoursEnd: string;
  paused: boolean;
  accountEnabled: Record<string, boolean>;
}

export interface UpdateInfo {
  currentVersion: string;
  version: string;
  notes: string | null;
}

export interface UpdatePreferences {
  checkOnStartup: boolean;
}

export interface AppearanceColorOverrides {
  page: string | null;
  surface: string | null;
  surfaceRaised: string | null;
  text: string | null;
  textMuted: string | null;
  border: string | null;
  topbar: string | null;
  topbarText: string | null;
}

export interface AppearanceTile {
  id: string;
  visible: boolean;
  size: "small" | "medium" | "large";
}

export interface AppearanceSettings {
  theme: "system" | "light" | "dark";
  accent: string;
  colors: AppearanceColorOverrides;
  fontSize: "small" | "medium" | "large";
  density: "compact" | "comfortable" | "large";
  cornerRadius: number;
  surface: "glass" | "solid";
  tileOpacity: number;
  background: {
    preset: "aurora" | "sunset" | "meadow" | "ocean" | "cream" | "slate" | "image" | "none";
    imageId: string | null;
    fit: "cover" | "contain" | "tile";
    blur: number;
    dim: number;
    tint: string;
    tintOpacity: number;
  };
  tiles: AppearanceTile[];
}

export interface AppearanceThemeSlot {
  id: string;
  name: string;
  builtIn: boolean;
  settings: AppearanceSettings;
}

export interface AppearanceLibrary {
  activeThemeId: string;
  themes: AppearanceThemeSlot[];
}

export interface AppearanceResponse {
  settings: AppearanceSettings;
  library: AppearanceLibrary;
  backgroundDataUrl: string | null;
  backgroundError: string | null;
}

export interface WilmaHomework {
  date: string;
  text: string;
  row: number;
  group_id: number | null;
  subject: string;
  course: string;
}

export interface WilmaExam {
  id: number;
  date: string;
  info: string | null;
  subject: string;
  course: string;
  name: string;
  grade: string | null;
  verbal_grade: string | null;
  seen: string | null;
  course_id: number | null;
  group_id: number | null;
  teachers: WilmaCourseTeacher[];
}

export interface WilmaCourseTeacher {
  id: number | null;
  name: string;
  code: string;
}

export interface WilmaCourse {
  id: number;
  name: string;
  code: string;
  caption: string;
  course_id: number | null;
  start_date: string | null;
  end_date: string | null;
  committed: boolean;
  active: boolean;
  teachers: WilmaCourseTeacher[];
  homework: WilmaHomework[];
  exams: WilmaExam[];
}

export interface WilmaOverview {
  courses: WilmaCourse[];
  exams: WilmaExam[];
  skipped_invalid_courses: number;
  skipped_invalid_exams: number;
  skipped_invalid_homework: number;
}

export interface WilmaLesson {
  date: string;
  start: string;
  end: string;
  groups: {
    id: number | null;
    course_id: number | null;
    short_caption: string;
    caption: string;
    full_caption: string;
    class_name: string | null;
    teachers: { caption: string; long_caption: string }[];
    rooms: { caption: string; long_caption: string }[];
  }[];
  class_name: string | null;
  color: string | null;
  reservation_id: number | null;
  schedule_id: number | null;
}

export interface WilmaWeekSchedule {
  week_start: string;
  lessons: WilmaLesson[];
  terms: { name: string; start_date: string; end_date: string }[];
  skipped_invalid_lessons: number;
  skipped_invalid_terms: number;
}

export interface WilmaMessage {
  Id: number;
  Subject: string;
  TimeStamp: string | null;
  Sender: string;
  Status: number | null;
  CachedPreview: string | null;
}

export interface WilmaMessageList {
  messages: WilmaMessage[];
  skipped_invalid_items: number;
}

export type WilmaMessageFolder =
  | "inbox"
  | "archive"
  | "outbox"
  | "drafts"
  | "appointments";

export interface WilmaPrintableMessage {
  subject: string;
  sender: string | null;
  recipients: string[];
  sentAt: string | null;
  markdown: string;
  replies: WilmaPrintableMessageReply[];
}

export interface WilmaPrintableMessageReply {
  subject: string | null;
  sender: string | null;
  sentAt: string | null;
  markdown: string;
}

export interface CachedMessageSearchResult {
  id: string;
  subject: string;
  sender: string;
  timestamp: string | null;
  excerpt: string;
}

export interface WilmaBulletin {
  id: number;
  title: string;
  section: "current" | "permanent" | "old" | null;
  date: string | null;
  author: string | null;
  audience: string | null;
  content: string | null;
}

export interface WilmaAttendanceReport {
  marks: WilmaAttendanceMark[];
  types: WilmaAttendanceMarkType[];
}

export interface WilmaAttendanceMarkType {
  id: number;
  code: string;
  description: string;
  color: string | null;
}

export interface WilmaAttendanceMark {
  date: string;
  mark_type: WilmaAttendanceMarkType;
  title: string;
  name: string | null;
  hour: number | null;
  course: string | null;
  comment: string | null;
  teacher: string | null;
  teacher_code: string | null;
  clarification: string | null;
  key: string;
}

export type AttendanceRangeName =
  | "fourWeeks"
  | "autumn"
  | "spring"
  | "schoolYear"
  | "period"
  | "custom";

export interface AttendanceRangeRequest {
  range: AttendanceRangeName;
  period?: number;
  startDate?: string;
  endDate?: string;
}

export interface WilmaRole {
  name: string;
  type: string;
  primusId: number | null;
  slug: string;
  schools: { id: number | null; caption: string }[];
}

export interface NativeLoginResponse {
  roles: WilmaRole[];
  selectedRole: number | null;
}

export function isDesktopApp(): boolean {
  return isTauri();
}

export function getAccounts(): Promise<AccountsResponse> {
  return invoke<AccountsResponse>("get_accounts");
}

export function getTrayPopupData(): Promise<TrayPopupData> {
  return invoke<TrayPopupData>("get_tray_popup_data");
}

export function trayPopupAction(action: TrayPopupAction): Promise<void> {
  return invoke<void>("tray_popup_action", { action });
}

export function setLanguage(language: Language): Promise<AccountsResponse> {
  return invoke<AccountsResponse>("set_language", { language });
}

export function getNotificationSettings(): Promise<NotificationSettings> {
  return invoke<NotificationSettings>("get_notification_settings");
}

export function setNotificationSettings(
  settings: NotificationSettingsInput,
): Promise<NotificationSettings> {
  return invoke<NotificationSettings>("set_notification_settings", { settings });
}

export function acknowledgeNotice(): Promise<AccountsResponse> {
  return invoke<AccountsResponse>("acknowledge_notice");
}

export function addAccount(label: string, url: string): Promise<WilmaAccount> {
  return invoke<WilmaAccount>("add_account", { label, url });
}

export function removeAccount(id: string): Promise<AccountsResponse> {
  return invoke<AccountsResponse>("remove_account", { id });
}

export function selectAccount(id: string): Promise<AccountsResponse> {
  return invoke<AccountsResponse>("select_account", { id });
}

export function loginNativeAccount(id: string): Promise<NativeLoginResponse> {
  return invoke<NativeLoginResponse>("login_native_account", { id });
}

export function authenticateNativeAccount(
  id: string,
  username: string,
  password: string,
  rememberMe: boolean,
): Promise<NativeLoginResponse> {
  return invoke<NativeLoginResponse>("authenticate_native_account", {
    id,
    username,
    password,
    rememberMe,
  });
}

export function setNativeRole(
  id: string,
  roleIndex: number,
): Promise<NativeLoginResponse> {
  return invoke<NativeLoginResponse>("set_native_role", { id, roleIndex });
}

export function getNativeMessages(
  id: string,
  acknowledgeNewCount = true,
  folder: WilmaMessageFolder = "inbox",
): Promise<WilmaMessageList> {
  return invoke<WilmaMessageList>("get_native_messages", {
    id,
    folder,
    acknowledgeNewCount,
  });
}

export function getNativeMessage(
  id: string,
  messageId: number,
): Promise<WilmaPrintableMessage> {
  return invoke<WilmaPrintableMessage>("get_native_message", { id, messageId });
}

export function searchCachedMessages(
  id: string,
  query: string,
): Promise<CachedMessageSearchResult[]> {
  return invoke<CachedMessageSearchResult[]>("search_cached_messages", { id, query });
}

export function getNativeBulletins(id: string): Promise<WilmaBulletin[]> {
  return invoke<WilmaBulletin[]>("get_native_bulletins", { id });
}

export function getNativeBulletin(
  id: string,
  newsId: number,
): Promise<WilmaBulletin> {
  return invoke<WilmaBulletin>("get_native_bulletin", { id, newsId });
}

export function getNativeOverview(id: string): Promise<WilmaOverview> {
  return invoke<WilmaOverview>("get_native_overview", { id });
}

export function getNativeSchedule(id: string, date: string): Promise<WilmaWeekSchedule> {
  return invoke<WilmaWeekSchedule>("get_native_schedule", { id, date });
}

export function saveCalendar(calendar: string): Promise<boolean> {
  return invoke<boolean>("save_calendar", { calendar });
}

export function getNativeAttendance(
  id: string,
  request: AttendanceRangeRequest = { range: "schoolYear" },
): Promise<WilmaAttendanceReport> {
  return invoke<WilmaAttendanceReport>("get_native_attendance", {
    id,
    range: request.range,
    period: request.period ?? null,
    startDate: request.startDate ?? null,
    endDate: request.endDate ?? null,
  });
}

export function getAppearance(id: string): Promise<AppearanceResponse> {
  return invoke<AppearanceResponse>("get_appearance", { id });
}

export function setAppearance(
  id: string,
  settings: AppearanceSettings,
): Promise<AppearanceResponse> {
  return invoke<AppearanceResponse>("set_appearance", { id, settings });
}

export function setAppearanceLibrary(
  id: string,
  library: AppearanceLibrary,
): Promise<AppearanceResponse> {
  return invoke<AppearanceResponse>("set_appearance_library", { id, library });
}

export function importBackgroundImage(id: string): Promise<AppearanceResponse | null> {
  return invoke<AppearanceResponse | null>("import_background_image", { id });
}

export function removeBackgroundImage(id: string): Promise<AppearanceResponse> {
  return invoke<AppearanceResponse>("remove_background_image", { id });
}

export function exportAppearance(id: string, includeImage: boolean): Promise<boolean> {
  return invoke<boolean>("export_appearance", { id, includeImage });
}

export function importAppearance(
  id: string,
  includeImage: boolean,
): Promise<AppearanceResponse | null> {
  return invoke<AppearanceResponse | null>("import_appearance", { id, includeImage });
}

export function checkForUpdates(): Promise<UpdateInfo | null> {
  return invoke<UpdateInfo | null>("check_for_updates");
}

export function getUpdatePreferences(): Promise<UpdatePreferences> {
  return invoke<UpdatePreferences>("get_update_preferences");
}

export function setUpdateCheckOnStartup(enabled: boolean): Promise<UpdatePreferences> {
  return invoke<UpdatePreferences>("set_update_check_on_startup", { enabled });
}

export function installUpdate(version: string): Promise<void> {
  return invoke<void>("install_update", { version });
}
