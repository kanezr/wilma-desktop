import { create } from "zustand";
import {
  exportAppearance,
  getAppearance,
  importAppearance,
  importBackgroundImage,
  removeBackgroundImage,
  setAppearance,
  setAppearanceLibrary,
} from "../lib/tauri";
import type {
  AppearanceLibrary,
  AppearanceResponse,
  AppearanceSettings,
} from "../lib/tauri";

interface AppearanceState {
  accountId: string | null;
  loading: boolean;
  settings: AppearanceSettings | null;
  library: AppearanceLibrary | null;
  backgroundDataUrl: string | null;
  backgroundError: string | null;
  error: string | null;
  load: (accountId: string) => Promise<void>;
  updateSettings: (settings: AppearanceSettings) => void;
  updateLibrary: (library: AppearanceLibrary) => Promise<void>;
  importImage: () => Promise<void>;
  removeImage: () => Promise<void>;
  exportTheme: (includeImage: boolean) => Promise<boolean>;
  importTheme: (includeImage: boolean) => Promise<void>;
  clearError: () => void;
  persistLibrary: (accountId: string, library: AppearanceLibrary) => Promise<void>;
}

let saveTimer: ReturnType<typeof setTimeout> | undefined;
let loadSequence = 0;

function responseState(response: AppearanceResponse) {
  return {
    settings: response.settings,
    library: response.library,
    backgroundDataUrl: response.backgroundDataUrl,
    backgroundError: response.backgroundError,
    error: null,
  };
}

function activeThemeSettings(
  library: AppearanceLibrary,
  settings: AppearanceSettings,
): AppearanceLibrary {
  return {
    ...library,
    themes: library.themes.map((theme) =>
      theme.id === library.activeThemeId ? { ...theme, settings } : theme,
    ),
  };
}

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export const useAppearanceStore = create<AppearanceState>((set, get) => ({
  accountId: null,
  loading: false,
  settings: null,
  library: null,
  backgroundDataUrl: null,
  backgroundError: null,
  error: null,

  load: async (accountId) => {
    const sequence = ++loadSequence;
    const accountChanged = get().accountId !== accountId;
    if (saveTimer) clearTimeout(saveTimer);
    set({
      accountId,
      loading: true,
      error: null,
      ...(accountChanged
        ? {
            settings: null,
            library: null,
            backgroundDataUrl: null,
            backgroundError: null,
          }
        : {}),
    });
    try {
      const response = await getAppearance(accountId);
      if (sequence === loadSequence) {
        set({ ...responseState(response), loading: false });
      }
    } catch (error) {
      if (sequence === loadSequence) {
        set({ loading: false, error: errorText(error) });
      }
    }
  },

  updateSettings: (settings) => {
    const { accountId, library } = get();
    if (!accountId || !library) {
      set({ settings });
      return;
    }

    const activeTheme = library.themes.find(
      (theme) => theme.id === library.activeThemeId,
    );
    if (!activeTheme) {
      set({ error: "The active theme is missing from the saved theme library." });
      return;
    }

    if (activeTheme.builtIn) {
      if (library.themes.length >= 25) {
        set({ error: "All 25 theme slots are in use. Delete a custom theme first." });
        return;
      }
      const id = crypto.randomUUID();
      const editableLibrary: AppearanceLibrary = {
        activeThemeId: id,
        themes: [
          ...library.themes,
          {
            id,
            name: `${activeTheme.name} copy`,
            builtIn: false,
            settings,
          },
        ],
      };
      set({ settings, library: editableLibrary, error: null });
      void get()
        .persistLibrary(accountId, editableLibrary)
        .catch((error: unknown) => set({ error: errorText(error) }));
      return;
    }

    const updatedLibrary = activeThemeSettings(library, settings);
    set({ settings, library: updatedLibrary, error: null });
    if (saveTimer) clearTimeout(saveTimer);
    saveTimer = setTimeout(async () => {
      if (get().accountId !== accountId) return;
      try {
        const response = await setAppearance(accountId, settings);
        if (get().accountId === accountId) set(responseState(response));
      } catch (error) {
        if (get().accountId === accountId) set({ error: errorText(error) });
      }
    }, 250);
  },

  updateLibrary: async (library) => {
    const accountId = get().accountId;
    if (!accountId) return;
    if (saveTimer) clearTimeout(saveTimer);
    const activeSettings = library.themes.find(
      (theme) => theme.id === library.activeThemeId,
    )?.settings;
    set({
      library,
      settings: activeSettings ?? get().settings,
      backgroundDataUrl: null,
      error: null,
    });
    try {
      await get().persistLibrary(accountId, library);
    } catch (error) {
      set({ error: errorText(error) });
    }
  },

  importImage: async () => {
    const accountId = get().accountId;
    if (!accountId) return;
    try {
      const response = await importBackgroundImage(accountId);
      if (response) set(responseState(response));
    } catch (error) {
      set({ error: errorText(error) });
    }
  },

  removeImage: async () => {
    const accountId = get().accountId;
    if (!accountId) return;
    try {
      set(responseState(await removeBackgroundImage(accountId)));
    } catch (error) {
      set({ error: errorText(error) });
    }
  },

  exportTheme: async (includeImage) => {
    const accountId = get().accountId;
    if (!accountId) return false;
    try {
      return await exportAppearance(accountId, includeImage);
    } catch (error) {
      set({ error: errorText(error) });
      return false;
    }
  },

  importTheme: async (includeImage) => {
    const accountId = get().accountId;
    if (!accountId) return;
    try {
      const response = await importAppearance(accountId, includeImage);
      if (response) set(responseState(response));
    } catch (error) {
      set({ error: errorText(error) });
    }
  },

  clearError: () => set({ error: null }),

  persistLibrary: async (accountId: string, library: AppearanceLibrary) => {
    const response = await setAppearanceLibrary(accountId, library);
    if (get().accountId === accountId) set(responseState(response));
  },
}));
