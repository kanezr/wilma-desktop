import { create } from "zustand";
import type { AccountsResponse, Language } from "../lib/tauri";

export type ThemeMode = "system" | "light" | "dark";

interface AppState {
  accounts: AccountsResponse["accounts"];
  activeId: string | null;
  noticeAcknowledged: boolean;
  language: Language;
  themeMode: ThemeMode;
  bridgeReady: boolean;
  loading: boolean;
  error: string | null;
  setAccountsResponse: (response: AccountsResponse) => void;
  setLanguage: (language: Language) => void;
  setThemeMode: (themeMode: ThemeMode) => void;
  setBridgeReady: (bridgeReady: boolean) => void;
  setLoading: (loading: boolean) => void;
  setError: (error: string | null) => void;
}

export const useAppStore = create<AppState>((set) => ({
  accounts: [],
  activeId: null,
  noticeAcknowledged: false,
  language: "en",
  themeMode: "system",
  bridgeReady: false,
  loading: true,
  error: null,
  setAccountsResponse: (response) =>
    set({
      accounts: response.accounts,
      activeId: response.activeId,
      noticeAcknowledged: response.noticeAcknowledged,
      language: response.language,
      loading: false,
      error: null,
    }),
  setLanguage: (language) => set({ language }),
  setThemeMode: (themeMode) => set({ themeMode }),
  setBridgeReady: (bridgeReady) => set({ bridgeReady }),
  setLoading: (loading) => set({ loading }),
  setError: (error) => set({ error }),
}));
