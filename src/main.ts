import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import "./style.css";

interface Account {
  id: string;
  label: string;
  url: string;
}

type Language = "en" | "fi";

interface AccountsResponse {
  accounts: Account[];
  activeId: string | null;
  language: Language;
  noticeAcknowledged: boolean;
}

const translations = {
  en: {
    accounts: "Accounts",
    addAccount: "+ Add account",
    accountLabel: "Account label",
    schoolUrl: "School Wilma URL",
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
    invalidUrl: "Enter a valid HTTPS Wilma address, such as https://school.inschool.fi.",
    invalidLabel: "Enter an account label between 1 and 60 characters.",
  },
  fi: {
    accounts: "Tilit",
    addAccount: "+ Lisää tili",
    accountLabel: "Tilin nimi",
    schoolUrl: "Koulun Wilma-osoite",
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
    invalidUrl: "Anna kelvollinen Wilman HTTPS-osoite, esimerkiksi https://koulu.inschool.fi.",
    invalidLabel: "Anna tilille nimi, jossa on 1–60 merkkiä.",
  },
} as const;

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
const statusMessage = requiredElement<HTMLElement>("#status");
const networkStatus = requiredElement<HTMLElement>("#network-status");
const emptyState = requiredElement<HTMLElement>("#empty-state");
const languageSelect = requiredElement<HTMLSelectElement>("#language");
const disclaimerLanguageSelect =
  requiredElement<HTMLSelectElement>("#disclaimer-language");
const disclaimer = requiredElement<HTMLElement>("#disclaimer");
const acknowledgeButton = requiredElement<HTMLButtonElement>("#acknowledge-disclaimer");

let accounts: Account[] = [];
let activeId: string | null = null;
let pendingRemovalId: string | null = null;
let language: Language = "en";
let noticeAcknowledged = false;
let busy = false;

function t() {
  return translations[language];
}

function showStatus(message: string): void {
  statusMessage.textContent = message;
}

function errorText(error: unknown): string {
  const message = String(error);
  if (message.includes("valid HTTPS Wilma URL")) return t().invalidUrl;
  if (message.includes("account label between 1 and 60")) return t().invalidLabel;
  return message;
}

function applyLanguage(nextLanguage: Language): void {
  language = nextLanguage;
  document.documentElement.lang = language;
  languageSelect.value = language;
  disclaimerLanguageSelect.value = language;
  requiredElement<HTMLElement>("#accounts-heading").textContent = t().accounts;
  openAddButton.textContent = t().addAccount;
  requiredElement<HTMLLabelElement>('label[for="account-label"]').textContent = t().accountLabel;
  requiredElement<HTMLLabelElement>('label[for="account-url"]').textContent = t().schoolUrl;
  requiredElement<HTMLButtonElement>('#account-form button[type="submit"]').textContent = t().add;
  cancelAddButton.textContent = t().cancel;
  requiredElement<HTMLElement>("#language-text").textContent = t().language;
  requiredElement<HTMLElement>("#disclaimer-language-text").textContent = t().language;
  requiredElement<HTMLElement>("#footer-notice").textContent = t().footer;
  requiredElement<HTMLElement>("#empty-state h1").textContent = t().welcome;
  requiredElement<HTMLElement>("#empty-state p").textContent = t().addToSignIn;
  requiredElement<HTMLElement>("#disclaimer-title").textContent = t().disclaimerTitle;
  requiredElement<HTMLElement>("#disclaimer-copy").textContent = t().disclaimerCopy;
  acknowledgeButton.textContent = t().acknowledge;
  document.title = "Wilma Desktop";
  renderAccounts();
  renderNetworkStatus();
}

function renderNetworkStatus(): void {
  networkStatus.textContent = navigator.onLine ? "" : t().offline;
  networkStatus.hidden = navigator.onLine;
}

function setBusy(value: boolean): void {
  busy = value;
  openAddButton.disabled = value;
  languageSelect.disabled = value;
  disclaimerLanguageSelect.disabled = value;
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

function applyResponse(result: AccountsResponse): void {
  accounts = result.accounts;
  activeId = result.activeId;
  noticeAcknowledged = result.noticeAcknowledged;
  applyLanguage(result.language);
  disclaimer.hidden = noticeAcknowledged;
}

async function refreshAccounts(): Promise<void> {
  applyResponse(await invoke<AccountsResponse>("get_accounts"));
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

openAddButton.addEventListener("click", () => {
  if (busy) return;
  accountForm.hidden = false;
  openAddButton.hidden = true;
  accountForm.querySelector<HTMLInputElement>('[name="label"]')?.focus();
});

cancelAddButton.addEventListener("click", () => {
  accountForm.reset();
  accountForm.hidden = true;
  openAddButton.hidden = false;
});

accountForm.addEventListener("submit", async (event) => {
  event.preventDefault();
  if (busy) return;

  const formData = new FormData(accountForm);
  const label = String(formData.get("label") ?? "").trim();
  const url = String(formData.get("url") ?? "").trim();
  if (label.length < 1 || [...label].length > 60) {
    showStatus(t().invalidLabel);
    return;
  }
  try {
    const parsedUrl = new URL(url);
    if (
      parsedUrl.protocol !== "https:" ||
      parsedUrl.username !== "" ||
      parsedUrl.password !== "" ||
      url.includes("?") ||
      url.includes("#")
    ) {
      showStatus(t().invalidUrl);
      return;
    }
  } catch {
    showStatus(t().invalidUrl);
    return;
  }

  setBusy(true);
  showStatus("");
  try {
    await invoke<Account>("add_account", { label, url });
    accountForm.reset();
    accountForm.hidden = true;
    openAddButton.hidden = false;
    await refreshAccounts();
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

void refreshAccounts().catch((error: unknown) => showStatus(errorText(error)));
window.addEventListener("online", renderNetworkStatus);
window.addEventListener("offline", renderNetworkStatus);
renderNetworkStatus();

void listen<AccountsResponse>("account-changed", (event) => {
  applyResponse(event.payload);
}).catch((error: unknown) => showStatus(errorText(error)));
void listen<string>("shortcut-error", (event) => {
  showStatus(event.payload);
}).catch((error: unknown) => showStatus(errorText(error)));
void listen<string>("native-status", (event) => {
  showStatus(event.payload);
}).catch((error: unknown) => showStatus(errorText(error)));
