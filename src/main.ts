import { invoke } from "@tauri-apps/api/core";
import "./style.css";

interface Account {
  id: string;
  label: string;
  url: string;
}

interface AccountsResponse {
  accounts: Account[];
  activeId: string | null;
}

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
const emptyState = requiredElement<HTMLElement>("#empty-state");

let accounts: Account[] = [];
let activeId: string | null = null;
let pendingRemovalId: string | null = null;
let busy = false;

function showStatus(message: string): void {
  statusMessage.textContent = message;
}

function setBusy(value: boolean): void {
  busy = value;
  openAddButton.disabled = value;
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
    removeButton.textContent = confirmingRemoval ? "Remove" : "×";
    removeButton.setAttribute(
      "aria-label",
      confirmingRemoval ? `Confirm removal of ${account.label}` : `Remove ${account.label}`,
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
      cancelButton.textContent = "Cancel";
      cancelButton.addEventListener("click", cancelAccountRemoval);
      row.append(cancelButton);
    }
    accountList.append(row);
  }
}

async function refreshAccounts(): Promise<void> {
  const result = await invoke<AccountsResponse>("get_accounts");
  accounts = result.accounts;
  activeId = result.activeId;
  renderAccounts();
}

async function selectAccount(id: string): Promise<void> {
  if (busy) return;
  setBusy(true);
  showStatus("");
  try {
    const result = await invoke<AccountsResponse>("select_account", { id });
    accounts = result.accounts;
    activeId = result.activeId;
    renderAccounts();
  } catch (error) {
    showStatus(String(error));
  } finally {
    setBusy(false);
  }
}

async function removeAccount(account: Account): Promise<void> {
  if (busy || pendingRemovalId !== account.id) return;
  setBusy(true);
  showStatus("Removing account and clearing its local data...");
  try {
    const result = await invoke<AccountsResponse>("remove_account", { id: account.id });
    accounts = result.accounts;
    activeId = result.activeId;
    pendingRemovalId = null;
    renderAccounts();
  } catch (error) {
    showStatus(String(error));
  } finally {
    setBusy(false);
  }
}

function requestAccountRemoval(account: Account): void {
  if (busy) return;
  pendingRemovalId = account.id;
  showStatus(`Confirm removal of "${account.label}" and erase its local Wilma data.`);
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
  const label = String(formData.get("label") ?? "");
  const url = String(formData.get("url") ?? "");
  setBusy(true);
  showStatus("");

  try {
    await invoke<Account>("add_account", { label, url });
    accountForm.reset();
    accountForm.hidden = true;
    openAddButton.hidden = false;
    await refreshAccounts();
  } catch (error) {
    showStatus(String(error));
  } finally {
    setBusy(false);
  }
});

void refreshAccounts().catch((error: unknown) => showStatus(String(error)));
