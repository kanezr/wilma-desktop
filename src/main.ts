import { getVersion } from "@tauri-apps/api/app";
import { listen } from "@tauri-apps/api/event";
import { invoke, isTauri } from "@tauri-apps/api/core";
import schoolDirectory from "./wilma-schools.json";
import "./style.css";

interface Account {
  id: string;
  label: string;
  url: string;
}

type Language = "en" | "fi";

interface WilmaSchool {
  name: string;
  url: string;
}

interface AccountsResponse {
  accounts: Account[];
  activeId: string | null;
  language: Language;
  noticeAcknowledged: boolean;
}

interface DebugCaptureSettings {
  available: boolean;
  enabled: boolean;
  directory: string | null;
}

interface DebugCaptureObservation {
  method: string;
  path: string;
  status: number;
  contentType: string;
}

interface MessageCacheUpdate {
  accountLabel: string;
  received: number;
  stored: number;
  totalCached: number;
  skipped: number;
  invalidOptionalFields: number;
  newMessages: number;
  baseline: boolean;
}

interface MessagePollFailure {
  accountLabel: string;
  retrySeconds: number;
}

interface ClearMessageCacheResponse {
  accountLabel: string;
  cleared: number;
}

interface NotificationSettingsResponse {
  messagesEnabled: boolean;
  minimizeToTray: boolean;
  quietHoursEnabled: boolean;
  quietHoursStart: string;
  quietHoursEnd: string;
  paused: boolean;
  accounts: { id: string; label: string; enabled: boolean }[];
}

interface UpdateInfo {
  currentVersion: string;
  version: string;
}

const translations = {
  en: {
    accounts: "Accounts",
    addAccount: "+ Add account",
    findSchool: "Find your school",
    searchSchools: "Search by school name or URL",
    schoolLabel: "Wilma school",
    selectSchool: "Choose a school",
    noSchoolsFound: "No matching schools",
    accountLabel: "Account label",
    add: "Add",
    cancel: "Cancel",
    remove: "Remove",
    confirmRemove: (label: string) => `Confirm removal of ${label}`,
    removeLabel: (label: string) => `Remove ${label}`,
    cancelRemoval: "Cancel",
    confirmRemoval: (label: string) =>
      `Confirm removal of "${label}" and erase its local Wilma data.`,
    removing: "Removing account and clearing its local data...",
    language: "Language",
    footer: "Unofficial client. Follow your school's rules.",
    welcome: "Welcome to Wilma Desktop",
    addToSignIn: "Add a school account to open its Wilma sign-in page.",
    disclaimerTitle: "Before you continue",
    disclaimerCopy:
      "Wilma Desktop is an unofficial client and is not affiliated with or endorsed by Visma. Use Wilma according to your school's rules. Your account sign-in is handled by the Wilma website.",
    acknowledge: "I understand and continue",
    offline: "No internet connection detected. Wilma may be unavailable.",
    invalidUrl: "Choose a school from the Wilma directory.",
    invalidLabel: "Enter an account label between 1 and 120 characters.",
    unsupportedAccount:
      "This saved account is not in the school directory. Remove it and add your school from the picker.",
    debugCaptureTitle: "Developer capture",
    debugCaptureLabel: "Capture Wilma list JSON responses",
    debugCaptureWarning:
      "Captures may contain personal data. They stay on this computer; redact them before sharing. Capture saves only same-origin GET JSON list responses (index_json and the exact /messages/list route); the request list below is metadata only.",
    debugCaptureFolder: "Capture folder",
    observedRequests: "Observed requests (last 12)",
    clearCachedMessages: "Delete cached messages",
    confirmClearMessages: "Confirm delete",
    cancelClearMessages: "Cancel",
    confirmClearMessagesFor: (label: string) =>
      `Delete the local message cache for "${label}"? This removes its SQLite file; Wilma data on the server is not affected.`,
    clearingMessages: "Deleting local message cache...",
    messagesCleared: (result: ClearMessageCacheResponse) =>
      `Deleted the local message cache for ${result.accountLabel} (${result.cleared} cached records).`,
    messageCacheUpdated: (update: MessageCacheUpdate) =>
      update.baseline
        ? `${update.accountLabel}: cached ${update.stored} of ${update.received} message entries (${update.totalCached} total; initial sync).`
        : `${update.accountLabel}: cached ${update.stored} of ${update.received} message entries (${update.totalCached} total; ${update.newMessages} newly detected).`,
    messagePollFailed: (failure: MessagePollFailure) =>
      `${failure.accountLabel}: message sync failed; retrying in about ${Math.ceil(failure.retrySeconds / 60)} minutes.`,
    messageSessionExpired: (label: string) =>
      `Wilma session expired for ${label}. Open the account and sign in again.`,
    messageCacheWarning: (warning: string) => `Message cache warning: ${warning}`,
    captureSaved: (label: string) => `Saved a JSON capture for ${label}.`,
    captureEnabled: "Capture enabled. Waiting for the Wilma webview bridge.",
    captureBridgeReady: (label: string) => `Capture bridge active for ${label}.`,
    captureSkipped: (reason: string) => `Capture skipped: ${reason}`,
    captureObserved: (observation: DebugCaptureObservation) =>
      `${observation.method} ${observation.path} — HTTP ${observation.status} — ${observation.contentType || "no content type"}`,
    notificationSettings: "Notifications and tray",
    minimizeToTray: "Minimize to tray on close",
    messageNotifications: "Message notifications",
    accountMessageNotifications: "Per-account message notifications",
    quietHours: "Quiet hours",
    quietHoursFrom: "From",
    quietHoursUntil: "Until",
    notificationsPaused: "Notifications are paused from the tray menu.",
    invalidQuietHours: "Quiet-hours start and end times must be different.",
    invalidQuietHoursTime: "Enter quiet-hours times in 24-hour HH:MM format.",
    checkForUpdates: "Check for updates",
    installUpdate: (version: string) => `Install update ${version}`,
    updateChecking: "Checking for updates...",
    updateAvailable: (version: string) =>
      `Version ${version} is available. Click to download and install.`,
    updateCurrent: (version: string) =>
      version === "" ? "Wilma Desktop is up to date." : `Wilma Desktop ${version} is up to date.`,
    updateDownloading: "Downloading and verifying update...",
    updateInstalling: "Starting the installer...",
    updateFailed: (error: string) => `Update failed: ${error}`,
  },
  fi: {
    accounts: "Tilit",
    addAccount: "+ Lisää tili",
    accountLabel: "Tilin nimi",
    findSchool: "Etsi koulua",
    searchSchools: "Hae koulun nimellä tai osoitteella",
    schoolLabel: "Wilma-koulu",
    selectSchool: "Valitse koulu",
    noSchoolsFound: "Kouluja ei löytynyt",
    add: "Lisää",
    cancel: "Peruuta",
    remove: "Poista",
    confirmRemove: (label: string) => `Vahvista tilin ${label} poistaminen`,
    removeLabel: (label: string) => `Poista ${label}`,
    cancelRemoval: "Peruuta",
    confirmRemoval: (label: string) =>
      `Vahvista tilin "${label}" poistaminen ja poista sen paikalliset Wilma-tiedot.`,
    removing: "Poistetaan tiliä ja tyhjennetään sen paikallisia tietoja...",
    language: "Kieli",
    footer: "Epävirallinen sovellus. Noudata koulusi sääntöjä.",
    welcome: "Tervetuloa Wilma Desktopiin",
    addToSignIn: "Avaa koulun Wilma-kirjautumissivu lisäämällä tili.",
    disclaimerTitle: "Ennen kuin jatkat",
    disclaimerCopy:
      "Wilma Desktop on epävirallinen sovellus, joka ei ole Visman kanssa sidoksissa eikä Visman hyväksymä. Käytä Wilmaa koulusi sääntöjen mukaisesti. Kirjautuminen tapahtuu Wilman verkkosivustolla.",
    acknowledge: "Ymmärrän ja jatkan",
    offline: "Internet-yhteyttä ei havaittu. Wilma ei ehkä ole käytettävissä.",
    invalidUrl: "Valitse koulu Wilma-koululuettelosta.",
    invalidLabel: "Anna tilin nimi, jossa on 1–120 merkkiä.",
    unsupportedAccount:
      "Tallennettua tiliä ei ole koululuettelossa. Poista tili ja lisää koulu valitsimesta.",
    debugCaptureTitle: "Kehittäjän tiedonkeruu",
    debugCaptureLabel: "Tallenna Wilman listojen JSON-vastaukset",
    debugCaptureWarning:
      "Tallenteet voivat sisältää henkilötietoja. Ne säilyvät tällä tietokoneella; poista henkilötiedot ennen jakamista. Tiedostoon tallennetaan vain Wilman saman alkuperän GET JSON index_json -vastaukset sekä tarkka /messages/list-reitti; alla oleva pyyntöluettelo sisältää vain metatietoja.",
    debugCaptureFolder: "Tallennuskansio",
    observedRequests: "Havaitut pyynnöt (12 viimeisintä)",
    clearCachedMessages: "Poista viestivälimuisti",
    confirmClearMessages: "Vahvista poistaminen",
    cancelClearMessages: "Peruuta",
    confirmClearMessagesFor: (label: string) =>
      `Poistetaanko tilin ${label} paikallinen viestivälimuisti ja sen SQLite-tiedosto? Tämä ei vaikuta Wilman palvelimella oleviin tietoihin.`,
    clearingMessages: "Poistetaan paikallista viestivälimuistia...",
    messagesCleared: (result: ClearMessageCacheResponse) =>
      `Tilin ${result.accountLabel} paikallinen viestivälimuisti poistettiin (${result.cleared} tietuetta).`,
    messageCacheUpdated: (update: MessageCacheUpdate) =>
      update.baseline
        ? `${update.accountLabel}: tallennettiin ${update.stored}/${update.received} viestitietuetta (${update.totalCached} yhteensä; alkulataus).`
        : `${update.accountLabel}: tallennettiin ${update.stored}/${update.received} viestitietuetta (${update.totalCached} yhteensä; ${update.newMessages} uutta viestiä).`,
    messagePollFailed: (failure: MessagePollFailure) =>
      `${failure.accountLabel}: viestien synkronointi epäonnistui; uusi yritys noin ${Math.ceil(failure.retrySeconds / 60)} minuutin kuluttua.`,
    messageSessionExpired: (label: string) =>
      `Wilma-istunto on päättynyt tilillä ${label}. Avaa tili ja kirjaudu uudelleen.`,
    messageCacheWarning: (warning: string) => `Viestivälimuistin varoitus: ${warning}`,
    captureSaved: (label: string) => `JSON-tallenne tallennettu tilille ${label}.`,
    captureEnabled: "Tallennus käytössä. Odotetaan Wilma-näkymän siltaa.",
    captureBridgeReady: (label: string) => `Tallennussilta käytössä tilillä ${label}.`,
    captureSkipped: (reason: string) => `Tallennus ohitettiin: ${reason}`,
    captureObserved: (observation: DebugCaptureObservation) =>
      `${observation.method} ${observation.path} — HTTP ${observation.status} — ${observation.contentType || "ei sisältötyyppiä"}`,
    notificationSettings: "Ilmoitukset ja ilmaisinalue",
    minimizeToTray: "Sulje ilmaisinalueelle",
    messageNotifications: "Viestien ilmoitukset",
    accountMessageNotifications: "Tilikohtaiset viesti-ilmoitukset",
    quietHours: "Hiljaiset tunnit",
    quietHoursFrom: "Alkaen",
    quietHoursUntil: "Asti",
    notificationsPaused: "Ilmoitukset on keskeytetty ilmaisinalueen valikosta.",
    invalidQuietHours: "Hiljaisten tuntien alku- ja loppuajan on oltava eri.",
    invalidQuietHoursTime: "Anna hiljaisten tuntien ajat 24 tunnin muodossa HH:MM.",
    checkForUpdates: "Tarkista päivitykset",
    installUpdate: (version: string) => `Asenna päivitys ${version}`,
    updateChecking: "Tarkistetaan päivityksiä...",
    updateAvailable: (version: string) =>
      `Versio ${version} on saatavilla. Lataa ja asenna napsauttamalla.`,
    updateCurrent: (version: string) =>
      version === "" ? "Wilma Desktop on ajan tasalla." : `Wilma Desktop ${version} on ajan tasalla.`,
    updateDownloading: "Ladataan ja tarkistetaan päivitystä...",
    updateInstalling: "Käynnistetään asennusohjelmaa...",
    updateFailed: (error: string) => `Päivitys epäonnistui: ${error}`,
  },
} as const;

const wilmaSchools: WilmaSchool[] = schoolDirectory;

function requiredElement<T extends HTMLElement>(selector: string): T {
  const element = document.querySelector<T>(selector);
  if (element === null) {
    throw new Error(`The account shell is missing ${selector}.`);
  }
  return element;
}

const accountList = requiredElement<HTMLElement>("#account-list");
const accountForm = requiredElement<HTMLFormElement>("#account-form");
const openAddButton = requiredElement<HTMLButtonElement>("#open-add");
const cancelAddButton = requiredElement<HTMLButtonElement>("#cancel-add");
const schoolSearch = requiredElement<HTMLInputElement>("#school-search");
const schoolSelect = requiredElement<HTMLSelectElement>("#school-select");
const selectedSchoolUrl = requiredElement<HTMLElement>("#selected-school-url");
const accountLabelInput = requiredElement<HTMLInputElement>("#account-label");
const statusMessage = requiredElement<HTMLElement>("#status");
const networkStatus = requiredElement<HTMLElement>("#network-status");
const debugCaptureSection = requiredElement<HTMLElement>("#debug-capture");
const debugCaptureToggle = requiredElement<HTMLInputElement>("#debug-capture-enabled");
const debugCaptureDirectory = requiredElement<HTMLElement>("#debug-capture-directory");
const messageCacheActions = requiredElement<HTMLElement>("#message-cache-actions");
const clearCachedMessagesButton =
  requiredElement<HTMLButtonElement>("#clear-cached-messages");
const confirmClearCachedMessagesButton =
  requiredElement<HTMLButtonElement>("#confirm-clear-cached-messages");
const cancelClearCachedMessagesButton =
  requiredElement<HTMLButtonElement>("#cancel-clear-cached-messages");
const notificationSettingsSection =
  requiredElement<HTMLDetailsElement>("#notification-settings");
const minimizeToTrayToggle =
  requiredElement<HTMLInputElement>("#minimize-to-tray");
const messageNotificationsToggle =
  requiredElement<HTMLInputElement>("#messages-notifications-enabled");
const quietHoursToggle =
  requiredElement<HTMLInputElement>("#quiet-hours-enabled");
const quietHoursStartInput =
  requiredElement<HTMLInputElement>("#quiet-hours-start");
const quietHoursEndInput =
  requiredElement<HTMLInputElement>("#quiet-hours-end");
const accountNotificationSettings =
  requiredElement<HTMLElement>("#account-notification-settings");
const notificationsPausedNote =
  requiredElement<HTMLElement>("#notifications-paused-note");
const checkUpdatesButton = requiredElement<HTMLButtonElement>("#check-updates");
const updateStatus = requiredElement<HTMLElement>("#update-status");
const appVersionLabel = requiredElement<HTMLElement>("#app-version");
const debugCaptureObservations =
  requiredElement<HTMLUListElement>("#debug-capture-observations");
const emptyState = requiredElement<HTMLElement>("#empty-state");
const languageSelect = requiredElement<HTMLSelectElement>("#language");
const disclaimerLanguageSelect =
  requiredElement<HTMLSelectElement>("#disclaimer-language");
const disclaimer = requiredElement<HTMLElement>("#disclaimer");
const acknowledgeButton = requiredElement<HTMLButtonElement>("#acknowledge-disclaimer");

let accounts: Account[] = [];
let activeId: string | null = null;
let pendingRemovalId: string | null = null;
let pendingCacheClear = false;
let language: Language = "en";
let noticeAcknowledged = false;
let busy = false;
let suggestedLabel = "";
let notificationSettings: NotificationSettingsResponse | null = null;
let notificationSettingsSaving = false;
let pendingUpdate: UpdateInfo | null = null;
let updateState:
  | "idle"
  | "checking"
  | "available"
  | "current"
  | "downloading"
  | "installing"
  | "error" = "idle";
let updateBusy = false;
let updateError = "";
const observedRequests: DebugCaptureObservation[] = [];

function t() {
  return translations[language];
}

function showStatus(message: string): void {
  statusMessage.textContent = message;
}

function errorText(error: unknown): string {
  const message = String(error);
  if (message.includes("valid HTTPS Wilma URL")) return t().invalidUrl;
  if (message.includes("Choose a school from the built-in Wilma directory")) return t().invalidUrl;
  if (message.includes("account label between 1 and 120")) return t().invalidLabel;
  if (message.includes("not in the built-in Wilma directory")) return t().unsupportedAccount;
  if (message.includes("Quiet-hours start and end times must be different")) {
    return t().invalidQuietHours;
  }
  if (message.includes("quiet-hours time in 24-hour HH:MM format")) {
    return t().invalidQuietHoursTime;
  }
  return message;
}

function renderUpdateControls(): void {
  const updaterEnabled = isTauri() && !import.meta.env.DEV;
  checkUpdatesButton.hidden = !updaterEnabled;
  updateStatus.hidden = !updaterEnabled || updateState === "idle";
  checkUpdatesButton.disabled = updateBusy;
  checkUpdatesButton.textContent =
    pendingUpdate === null ? t().checkForUpdates : t().installUpdate(pendingUpdate.version);

  switch (updateState) {
    case "idle":
      updateStatus.textContent = "";
      break;
    case "checking":
      updateStatus.textContent = t().updateChecking;
      break;
    case "available":
      updateStatus.textContent =
        pendingUpdate === null ? "" : t().updateAvailable(pendingUpdate.version);
      break;
    case "current":
      updateStatus.textContent = t().updateCurrent(appVersionLabel.textContent ?? "");
      break;
    case "downloading":
      updateStatus.textContent = t().updateDownloading;
      break;
    case "installing":
      updateStatus.textContent = t().updateInstalling;
      break;
    case "error":
      updateStatus.textContent = t().updateFailed(updateError);
      break;
  }
}

async function checkForUpdates(): Promise<void> {
  if (!isTauri() || import.meta.env.DEV || updateBusy) return;

  updateBusy = true;
  updateState = "checking";
  updateError = "";
  renderUpdateControls();
  try {
    const update = await invoke<UpdateInfo | null>("check_for_updates");
    pendingUpdate = update;
    updateState = update === null ? "current" : "available";
  } catch (error) {
    updateError = String(error);
    updateState = "error";
  } finally {
    updateBusy = false;
    renderUpdateControls();
  }
}

async function installAvailableUpdate(): Promise<void> {
  if (pendingUpdate === null || updateBusy) return;

  const update = pendingUpdate;
  updateBusy = true;
  updateState = "downloading";
  renderUpdateControls();
  try {
    await invoke("install_update", { version: update.version });
  } catch (error) {
    updateError = String(error);
    updateState = "error";
    pendingUpdate = null;
  } finally {
    updateBusy = false;
    renderUpdateControls();
  }
}

checkUpdatesButton.addEventListener("click", () => {
  if (pendingUpdate === null) {
    void checkForUpdates();
  } else {
    void installAvailableUpdate();
  }
});

function normalizeSearch(value: string): string {
  return value.normalize("NFD").replace(/\p{Diacritic}/gu, "").toLocaleLowerCase("fi");
}

function updateSelectedSchool(): void {
  const school = wilmaSchools.find((entry) => entry.url === schoolSelect.value);
  if (school === undefined) {
    selectedSchoolUrl.hidden = true;
    selectedSchoolUrl.textContent = "";
    if (accountLabelInput.value === suggestedLabel) accountLabelInput.value = "";
    suggestedLabel = "";
    return;
  }

  selectedSchoolUrl.textContent = new URL(school.url).hostname;
  selectedSchoolUrl.hidden = false;
  if (accountLabelInput.value.trim() === "" || accountLabelInput.value === suggestedLabel) {
    accountLabelInput.value = school.name;
  }
  suggestedLabel = school.name;
}

function renderSchoolOptions(): void {
  const selectedUrl = schoolSelect.value;
  const query = normalizeSearch(schoolSearch.value.trim());
  const matches = wilmaSchools.filter((school) =>
    normalizeSearch(`${school.name} ${school.url}`).includes(query),
  );
  const placeholder = document.createElement("option");
  placeholder.value = "";
  placeholder.disabled = true;
  placeholder.defaultSelected = true;
  placeholder.selected = true;
  placeholder.textContent = matches.length > 0 ? t().selectSchool : t().noSchoolsFound;
  schoolSelect.replaceChildren(placeholder);

  for (const school of matches) {
    const option = document.createElement("option");
    option.value = school.url;
    option.textContent = `${school.name} (${new URL(school.url).hostname})`;
    schoolSelect.append(option);
  }

  schoolSelect.value = matches.some((school) => school.url === selectedUrl) ? selectedUrl : "";
  updateSelectedSchool();
}

function applyLanguage(nextLanguage: Language): void {
  language = nextLanguage;
  document.documentElement.lang = language;
  languageSelect.value = language;
  disclaimerLanguageSelect.value = language;
  requiredElement<HTMLElement>("#accounts-heading").textContent = t().accounts;
  openAddButton.textContent = t().addAccount;
  requiredElement<HTMLLabelElement>('label[for="school-search"]').textContent = t().findSchool;
  schoolSearch.placeholder = t().searchSchools;
  requiredElement<HTMLLabelElement>('label[for="school-select"]').textContent = t().schoolLabel;
  requiredElement<HTMLLabelElement>('label[for="account-label"]').textContent = t().accountLabel;
  requiredElement<HTMLButtonElement>('#account-form button[type="submit"]').textContent = t().add;
  cancelAddButton.textContent = t().cancel;
  requiredElement<HTMLElement>("#language-text").textContent = t().language;
  requiredElement<HTMLElement>("#disclaimer-language-text").textContent = t().language;
  requiredElement<HTMLElement>("#footer-notice").textContent = t().footer;
  requiredElement<HTMLElement>("#debug-capture-title").textContent = t().debugCaptureTitle;
  requiredElement<HTMLElement>("#debug-capture-label").textContent = t().debugCaptureLabel;
  requiredElement<HTMLElement>("#debug-capture-warning").textContent = t().debugCaptureWarning;
  requiredElement<HTMLElement>("#debug-capture-folder-label").textContent = t().debugCaptureFolder;
  requiredElement<HTMLElement>("#debug-capture-observations-label").textContent =
    t().observedRequests;
  clearCachedMessagesButton.textContent = t().clearCachedMessages;
  confirmClearCachedMessagesButton.textContent = t().confirmClearMessages;
  cancelClearCachedMessagesButton.textContent = t().cancelClearMessages;
  requiredElement<HTMLElement>("#notification-settings-title").textContent =
    t().notificationSettings;
  requiredElement<HTMLElement>("#minimize-to-tray-label").textContent = t().minimizeToTray;
  requiredElement<HTMLElement>("#messages-notifications-label").textContent =
    t().messageNotifications;
  requiredElement<HTMLElement>("#quiet-hours-enabled-label").textContent = t().quietHours;
  requiredElement<HTMLElement>("#quiet-hours-start-label").textContent = t().quietHoursFrom;
  requiredElement<HTMLElement>("#quiet-hours-end-label").textContent = t().quietHoursUntil;
  requiredElement<HTMLElement>("#empty-state h1").textContent = t().welcome;
  requiredElement<HTMLElement>("#empty-state p").textContent = t().addToSignIn;
  requiredElement<HTMLElement>("#disclaimer-title").textContent = t().disclaimerTitle;
  requiredElement<HTMLElement>("#disclaimer-copy").textContent = t().disclaimerCopy;
  acknowledgeButton.textContent = t().acknowledge;
  document.title = "Wilma Desktop";
  renderSchoolOptions();
  renderAccounts();
  renderMessageCacheActions();
  renderNotificationSettings();
  renderUpdateControls();
  renderDebugCaptureObservations();
  renderNetworkStatus();
}

function renderNetworkStatus(): void {
  networkStatus.textContent = navigator.onLine ? "" : t().offline;
  networkStatus.hidden = navigator.onLine;
}

function updateMessagePollingNetworkStatus(): void {
  renderNetworkStatus();
  void invoke("set_message_polling_online", { online: navigator.onLine })
    .catch((error: unknown) => showStatus(errorText(error)));
}

function renderDebugCaptureObservations(): void {
  debugCaptureObservations.replaceChildren();
  for (const observation of observedRequests) {
    const item = document.createElement("li");
    item.textContent = t().captureObserved(observation);
    debugCaptureObservations.append(item);
  }
}

function setBusy(value: boolean): void {
  busy = value;
  openAddButton.disabled = value;
  schoolSearch.disabled = value;
  schoolSelect.disabled = value;
  accountLabelInput.disabled = value;
  languageSelect.disabled = value;
  disclaimerLanguageSelect.disabled = value;
  debugCaptureToggle.disabled = value;
  clearCachedMessagesButton.disabled = value;
  confirmClearCachedMessagesButton.disabled = value;
  cancelClearCachedMessagesButton.disabled = value;
  setNotificationControlsDisabled(value || notificationSettingsSaving);
  for (const button of accountList.querySelectorAll("button")) {
    button.disabled = value;
  }
}

function renderAccounts(): void {
  accountList.replaceChildren();
  emptyState.hidden = accounts.length > 0;

  for (const account of accounts) {
    const row = document.createElement("div");
    row.className = "account-row";
    if (account.id === activeId) {
      row.classList.add("active");
    }

    const selectButton = document.createElement("button");
    selectButton.className = "account-select";
    selectButton.type = "button";
    const label = document.createElement("span");
    label.className = "account-label";
    label.textContent = account.label;
    const school = document.createElement("span");
    school.className = "account-school";
    school.textContent = new URL(account.url).hostname;
    selectButton.append(label, school);
    selectButton.addEventListener("click", () => void selectAccount(account.id));

    const removeButton = document.createElement("button");
    const confirmingRemoval = account.id === pendingRemovalId;
    removeButton.className = confirmingRemoval ? "confirm-remove" : "remove-button";
    removeButton.type = "button";
    removeButton.textContent = confirmingRemoval ? t().remove : "×";
    removeButton.setAttribute(
      "aria-label",
      confirmingRemoval ? t().confirmRemove(account.label) : t().removeLabel(account.label),
    );
    removeButton.addEventListener("click", () => {
      if (confirmingRemoval) {
        void removeAccount(account);
      } else {
        requestAccountRemoval(account);
      }
    });

    row.append(selectButton, removeButton);
    if (confirmingRemoval) {
      const cancelButton = document.createElement("button");
      cancelButton.className = "cancel-remove";
      cancelButton.type = "button";
      cancelButton.textContent = t().cancelRemoval;
      cancelButton.addEventListener("click", cancelAccountRemoval);
      row.append(cancelButton);
    }
    accountList.append(row);
  }
}

function renderMessageCacheActions(): void {
  messageCacheActions.hidden = activeId === null;
  clearCachedMessagesButton.hidden = pendingCacheClear;
  confirmClearCachedMessagesButton.hidden = !pendingCacheClear;
  cancelClearCachedMessagesButton.hidden = !pendingCacheClear;
}

function renderNotificationSettings(): void {
  if (notificationSettings === null) {
    notificationSettingsSection.hidden = true;
    return;
  }
  notificationSettingsSection.hidden = false;
  minimizeToTrayToggle.checked = notificationSettings.minimizeToTray;
  messageNotificationsToggle.checked = notificationSettings.messagesEnabled;
  quietHoursToggle.checked = notificationSettings.quietHoursEnabled;
  quietHoursStartInput.value = notificationSettings.quietHoursStart;
  quietHoursEndInput.value = notificationSettings.quietHoursEnd;
  quietHoursStartInput.disabled = !notificationSettings.quietHoursEnabled;
  quietHoursEndInput.disabled = !notificationSettings.quietHoursEnabled;
  notificationsPausedNote.hidden = !notificationSettings.paused;
  notificationsPausedNote.textContent = t().notificationsPaused;
  accountNotificationSettings.replaceChildren();

  if (notificationSettings.accounts.length > 0) {
    const heading = document.createElement("strong");
    heading.textContent = t().accountMessageNotifications;
    accountNotificationSettings.append(heading);
  }
  for (const account of notificationSettings.accounts) {
    const label = document.createElement("label");
    label.className = "setting-toggle account-notification-toggle";
    const checkbox = document.createElement("input");
    checkbox.type = "checkbox";
    checkbox.checked = account.enabled;
    checkbox.dataset.accountId = account.id;
    checkbox.disabled = busy || notificationSettingsSaving;
    checkbox.addEventListener("change", () => void saveNotificationSettings());
    const text = document.createElement("span");
    text.textContent = account.label;
    label.append(checkbox, text);
    accountNotificationSettings.append(label);
  }
  setNotificationControlsDisabled(busy || notificationSettingsSaving);
}

function setNotificationControlsDisabled(disabled: boolean): void {
  minimizeToTrayToggle.disabled = disabled;
  messageNotificationsToggle.disabled = disabled;
  quietHoursToggle.disabled = disabled;
  quietHoursStartInput.disabled = disabled || !quietHoursToggle.checked;
  quietHoursEndInput.disabled = disabled || !quietHoursToggle.checked;
  for (const checkbox of accountNotificationSettings.querySelectorAll("input")) {
    checkbox.disabled = disabled;
  }
}

function applyResponse(result: AccountsResponse): void {
  accounts = result.accounts;
  activeId = result.activeId;
  pendingCacheClear = false;
  noticeAcknowledged = result.noticeAcknowledged;
  applyLanguage(result.language);
  disclaimer.hidden = noticeAcknowledged;
  renderMessageCacheActions();
}

async function refreshAccounts(): Promise<void> {
  applyResponse(await invoke<AccountsResponse>("get_accounts"));
}

async function refreshNotificationSettings(): Promise<void> {
  notificationSettings = await invoke<NotificationSettingsResponse>(
    "get_notification_settings",
  );
  renderNotificationSettings();
}

async function saveNotificationSettings(): Promise<void> {
  if (notificationSettings === null || notificationSettingsSaving) return;
  const accountEnabled: Record<string, boolean> = {};
  for (const checkbox of accountNotificationSettings.querySelectorAll<HTMLInputElement>(
    "input[data-account-id]",
  )) {
    const id = checkbox.dataset.accountId;
    if (id !== undefined) accountEnabled[id] = checkbox.checked;
  }
  notificationSettingsSaving = true;
  setNotificationControlsDisabled(true);
  try {
    notificationSettings = await invoke<NotificationSettingsResponse>(
      "set_notification_settings",
      {
        settings: {
          messagesEnabled: messageNotificationsToggle.checked,
          minimizeToTray: minimizeToTrayToggle.checked,
          quietHoursEnabled: quietHoursToggle.checked,
          quietHoursStart: quietHoursStartInput.value,
          quietHoursEnd: quietHoursEndInput.value,
          accountEnabled,
        },
      },
    );
    renderNotificationSettings();
  } catch (error) {
    let refreshError: unknown;
    try {
      await refreshNotificationSettings();
    } catch (nextError) {
      refreshError = nextError;
    }
    showStatus(
      refreshError === undefined
        ? errorText(error)
        : `${errorText(error)}; ${errorText(refreshError)}`,
    );
  } finally {
    notificationSettingsSaving = false;
    setNotificationControlsDisabled(busy);
  }
}

async function selectAccount(id: string): Promise<void> {
  if (busy) return;
  setBusy(true);
  showStatus("");
  try {
    applyResponse(await invoke<AccountsResponse>("select_account", { id }));
  } catch (error) {
    showStatus(errorText(error));
  } finally {
    setBusy(false);
  }
}

async function removeAccount(account: Account): Promise<void> {
  if (busy || pendingRemovalId !== account.id) return;
  setBusy(true);
  showStatus(t().removing);
  try {
    applyResponse(await invoke<AccountsResponse>("remove_account", { id: account.id }));
    pendingRemovalId = null;
    await refreshNotificationSettings();
  } catch (error) {
    showStatus(errorText(error));
  } finally {
    setBusy(false);
    renderAccounts();
  }
}

function requestAccountRemoval(account: Account): void {
  if (busy) return;
  pendingRemovalId = account.id;
  showStatus(t().confirmRemoval(account.label));
  renderAccounts();
}

function cancelAccountRemoval(): void {
  if (busy) return;
  pendingRemovalId = null;
  showStatus("");
  renderAccounts();
}

async function clearCachedMessages(): Promise<void> {
  if (busy || !pendingCacheClear || activeId === null) return;
  const account = accounts.find((entry) => entry.id === activeId);
  if (account === undefined) return;
  setBusy(true);
  showStatus(t().clearingMessages);
  try {
    const result = await invoke<ClearMessageCacheResponse>("clear_cached_messages", {
      id: account.id,
    });
    pendingCacheClear = false;
    showStatus(t().messagesCleared(result));
  } catch (error) {
    showStatus(errorText(error));
  } finally {
    setBusy(false);
    renderMessageCacheActions();
  }
}

clearCachedMessagesButton.addEventListener("click", () => {
  const account = accounts.find((entry) => entry.id === activeId);
  if (busy || account === undefined) return;
  pendingCacheClear = true;
  showStatus(t().confirmClearMessagesFor(account.label));
  renderMessageCacheActions();
});
confirmClearCachedMessagesButton.addEventListener("click", () =>
  void clearCachedMessages(),
);
cancelClearCachedMessagesButton.addEventListener("click", () => {
  if (busy) return;
  pendingCacheClear = false;
  showStatus("");
  renderMessageCacheActions();
});

openAddButton.addEventListener("click", () => {
  if (busy) return;
  accountForm.hidden = false;
  openAddButton.hidden = true;
  schoolSearch.focus();
});

schoolSearch.addEventListener("input", renderSchoolOptions);
schoolSelect.addEventListener("change", updateSelectedSchool);

function resetAccountForm(): void {
  accountForm.reset();
  schoolSearch.value = "";
  suggestedLabel = "";
  renderSchoolOptions();
}

cancelAddButton.addEventListener("click", () => {
  resetAccountForm();
  accountForm.hidden = true;
  openAddButton.hidden = false;
});

accountForm.addEventListener("submit", async (event) => {
  event.preventDefault();
  if (busy) return;

  const formData = new FormData(accountForm);
  const label = String(formData.get("label") ?? "").trim();
  const url = String(formData.get("url") ?? "").trim();
  if (label.length < 1 || [...label].length > 120) {
    showStatus(t().invalidLabel);
    return;
  }
  if (!wilmaSchools.some((school) => school.url === url)) {
    showStatus(t().invalidUrl);
    return;
  }

  setBusy(true);
  showStatus("");
  try {
    await invoke<Account>("add_account", { label, url });
    resetAccountForm();
    accountForm.hidden = true;
    openAddButton.hidden = false;
    await refreshAccounts();
    await refreshNotificationSettings();
  } catch (error) {
    showStatus(errorText(error));
  } finally {
    setBusy(false);
  }
});

async function changeLanguage(value: string): Promise<void> {
  if (value !== "en" && value !== "fi") return;
  const previousLanguage = language;
  applyLanguage(value);
  setBusy(true);
  try {
    applyResponse(await invoke<AccountsResponse>("set_language", { language: value }));
  } catch (error) {
    applyLanguage(previousLanguage);
    showStatus(errorText(error));
  } finally {
    setBusy(false);
  }
}

languageSelect.addEventListener("change", () => void changeLanguage(languageSelect.value));
disclaimerLanguageSelect.addEventListener("change", () =>
  void changeLanguage(disclaimerLanguageSelect.value),
);
minimizeToTrayToggle.addEventListener("change", () => void saveNotificationSettings());
messageNotificationsToggle.addEventListener("change", () => void saveNotificationSettings());
quietHoursToggle.addEventListener("change", () => void saveNotificationSettings());
quietHoursStartInput.addEventListener("change", () => void saveNotificationSettings());
quietHoursEndInput.addEventListener("change", () => void saveNotificationSettings());

async function refreshDebugCaptureSettings(): Promise<void> {
  const settings = await invoke<DebugCaptureSettings>("get_debug_capture_settings");
  debugCaptureSection.hidden = !settings.available;
  debugCaptureToggle.checked = settings.enabled;
  debugCaptureDirectory.textContent = settings.directory ?? "";
}

debugCaptureToggle.addEventListener("change", async () => {
  const enabled = debugCaptureToggle.checked;
  debugCaptureToggle.disabled = true;
  showStatus("");
  try {
    const settings = await invoke<DebugCaptureSettings>("set_debug_capture_enabled", { enabled });
    debugCaptureToggle.checked = settings.enabled;
    debugCaptureDirectory.textContent = settings.directory ?? "";
    showStatus(enabled ? t().captureEnabled : "");
  } catch (error) {
    try {
      await refreshDebugCaptureSettings();
    } catch (refreshError) {
      showStatus(`${errorText(error)}; ${errorText(refreshError)}`);
      return;
    }
    showStatus(errorText(error));
  } finally {
    debugCaptureToggle.disabled = busy;
  }
});

acknowledgeButton.addEventListener("click", async () => {
  if (busy) return;
  setBusy(true);
  try {
    applyResponse(await invoke<AccountsResponse>("acknowledge_notice"));
  } catch (error) {
    showStatus(errorText(error));
  } finally {
    setBusy(false);
  }
});

renderSchoolOptions();
void refreshAccounts().catch((error: unknown) => showStatus(errorText(error)));
void refreshNotificationSettings().catch((error: unknown) => showStatus(errorText(error)));
void refreshDebugCaptureSettings().catch((error: unknown) => showStatus(errorText(error)));
window.addEventListener("online", updateMessagePollingNetworkStatus);
window.addEventListener("offline", updateMessagePollingNetworkStatus);
updateMessagePollingNetworkStatus();
renderUpdateControls();
if (isTauri()) {
  void getVersion()
    .then((version) => {
      appVersionLabel.textContent = `v${version}`;
      renderUpdateControls();
    })
    .catch((error: unknown) => console.error("Could not read the app version:", String(error)));
}
if (isTauri() && !import.meta.env.DEV) {
  void checkForUpdates();
}

void listen<AccountsResponse>("account-changed", (event) => {
  applyResponse(event.payload);
}).catch((error: unknown) => showStatus(errorText(error)));
void listen<string>("shortcut-error", (event) => {
  showStatus(event.payload);
}).catch((error: unknown) => showStatus(errorText(error)));
void listen<string>("native-status", (event) => {
  showStatus(event.payload);
}).catch((error: unknown) => showStatus(errorText(error)));
void listen<void>("notification-settings-updated", () => {
  void refreshNotificationSettings().catch((error: unknown) => showStatus(errorText(error)));
}).catch((error: unknown) => showStatus(errorText(error)));
void listen<string>("debug-capture-saved", (event) => {
  showStatus(t().captureSaved(event.payload));
}).catch((error: unknown) => showStatus(errorText(error)));
void listen<string>("debug-capture-bridge-ready", (event) => {
  showStatus(t().captureBridgeReady(event.payload));
}).catch((error: unknown) => showStatus(errorText(error)));
void listen<string>("debug-capture-skipped", (event) => {
  showStatus(t().captureSkipped(event.payload));
}).catch((error: unknown) => showStatus(errorText(error)));
void listen<MessageCacheUpdate>("message-cache-updated", (event) => {
  showStatus(t().messageCacheUpdated(event.payload));
}).catch((error: unknown) => showStatus(errorText(error)));
void listen<string>("message-cache-warning", (event) => {
  showStatus(t().messageCacheWarning(event.payload));
}).catch((error: unknown) => showStatus(errorText(error)));
void listen<MessagePollFailure>("message-poll-failed", (event) => {
  showStatus(t().messagePollFailed(event.payload));
}).catch((error: unknown) => showStatus(errorText(error)));
void listen<string>("message-session-expired", (event) => {
  showStatus(t().messageSessionExpired(event.payload));
}).catch((error: unknown) => showStatus(errorText(error)));
void listen<DebugCaptureObservation>("debug-capture-observed", (event) => {
  const observation = event.payload;
  const duplicate = observedRequests.some((entry) =>
    entry.method === observation.method &&
    entry.path === observation.path &&
    entry.status === observation.status &&
    entry.contentType === observation.contentType
  );
  if (duplicate) return;
  observedRequests.unshift(observation);
  observedRequests.splice(12);
  renderDebugCaptureObservations();
}).catch((error: unknown) => showStatus(errorText(error)));
