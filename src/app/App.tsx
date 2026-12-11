import { lazy, Suspense, useCallback, useEffect, useRef, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import {
  Activity,
  BookOpen,
  CalendarDays,
  ClipboardCheck,
  GraduationCap,
  Home,
  Languages,
  Mail,
  Megaphone,
  Moon,
  Settings,
  Sun,
} from "lucide-react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useTranslation } from "react-i18next";
import {
  Navigate,
  Route,
  Routes,
  useLocation,
  useNavigate,
} from "react-router-dom";
import {
  acknowledgeNotice,
  addAccount,
  authenticateNativeAccount,
  checkForUpdates,
  getAccounts,
  getNotificationSettings,
  getUpdatePreferences,
  isDesktopApp,
  installUpdate,
  loginNativeAccount,
  removeAccount,
  selectAccount,
  setLanguage,
  setNotificationSettings as persistNotificationSettings,
  setUpdateCheckOnStartup,
  setNativeRole,
} from "../lib/tauri";
import { clearRemovedAttendanceStorage } from "../lib/attendanceStorage";
import { clearRemovedMessageAnnotations } from "../lib/messageAnnotations";
import type {
  AccountsResponse,
  Language,
  NativeLoginResponse,
  NotificationSettings,
  NotificationSettingsInput,
  UpdateInfo,
  UpdatePreferences,
  WilmaAccount,
} from "../lib/tauri";
import {
  LoadingScreen,
  LoginScreen,
  NoticeScreen,
  RestoringScreen,
  RoleScreen,
} from "./AuthScreens";
import { classifyAuthError } from "./authErrors";
import type { AuthErrorCode } from "./authErrors";
import { useAppStore, type ThemeMode } from "./store";
import { AppearanceEditor } from "./AppearanceEditor";
import { Dashboard } from "./Dashboard";
import { WindowTitleBar } from "./WindowTitleBar";
import { useAppearanceStore } from "../theme/appearanceStore";
import type { SchoolDataKind } from "./SchoolDataPage";

const MessagesPage = lazy(() =>
  import("./MessagesPage").then((module) => ({ default: module.MessagesPage })),
);
const SchedulePage = lazy(() =>
  import("./SchedulePage").then((module) => ({ default: module.SchedulePage })),
);
const AttendancePage = lazy(() =>
  import("./AttendancePage").then((module) => ({ default: module.AttendancePage })),
);
const SchoolDataPage = lazy(() =>
  import("./SchoolDataPage").then((module) => ({ default: module.SchoolDataPage })),
);

type Screen =
  | "loading"
  | "notice"
  | "login"
  | "restoring"
  | "roles"
  | "main"
  | "notice-review"
  | "startup-error";

const MESSAGE_READ_NOTICE_STORAGE_KEY = "wilma:message-read-notice-never-show-again:v1";

const navigation = [
  { id: "home", icon: Home, path: "/" },
  { id: "messages", icon: Mail, path: "/messages" },
  { id: "schedule", icon: CalendarDays, path: "/schedule" },
  { id: "homework", icon: BookOpen, path: "/homework" },
  { id: "exams", icon: ClipboardCheck, path: "/exams" },
  { id: "grades", icon: GraduationCap, path: "/grades" },
  { id: "attendance", icon: Activity, path: "/attendance" },
  { id: "announcements", icon: Megaphone, path: "/announcements" },
  { id: "courses", icon: BookOpen, path: "/courses" },
  { id: "settings", icon: Settings, path: "/settings" },
] as const;

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function isSchoolDataKind(id: string): id is SchoolDataKind {
  return ["homework", "exams", "grades", "announcements", "courses"].includes(id);
}

export default function App() {
  const { t, i18n } = useTranslation();
  const location = useLocation();
  const navigate = useNavigate();
  const [version, setVersion] = useState("");
  const [startupUpdate, setStartupUpdate] = useState<UpdateInfo | null>(null);
  const [startupUpdateStatus, setStartupUpdateStatus] = useState<
    "idle" | "checking" | "available" | "installing" | "error"
  >("idle");
  const [startupUpdateError, setStartupUpdateError] = useState("");
  const [screen, setScreen] = useState<Screen>("loading");
  const [loginResult, setLoginResult] = useState<NativeLoginResponse | null>(null);
  const [authError, setAuthError] = useState<AuthErrorCode | null>(null);
  const [noticeError, setNoticeError] = useState(false);
  const [startupError, setStartupError] = useState("");
  const [busy, setBusy] = useState(false);
  const [deleteAccountDialogOpen, setDeleteAccountDialogOpen] = useState(false);
  const [forceNewAccount, setForceNewAccount] = useState(false);
  const [addingAccount, setAddingAccount] = useState(false);
  const [messageReadNoticePreference, setMessageReadNoticePreference] = useState(() => {
    try {
      return {
        disabled: window.localStorage.getItem(MESSAGE_READ_NOTICE_STORAGE_KEY) === "true",
        error: false,
      };
    } catch (error) {
      console.error("Could not read the message-read notice preference.", error);
      return { disabled: false, error: true };
    }
  });
  const accountBeforeAdding = useRef<string | null>(null);
  const navigationRef = useRef<HTMLElement | null>(null);
  const restoreInFlight = useRef(new Map<string, Promise<void>>());
  const startupCheckPromise = useRef<Promise<UpdateInfo | null> | null>(null);

  const accounts = useAppStore((state) => state.accounts);
  const activeId = useAppStore((state) => state.activeId);
  const noticeAcknowledged = useAppStore((state) => state.noticeAcknowledged);
  const language = useAppStore((state) => state.language);
  const themeMode = useAppStore((state) => state.themeMode);
  const savedTheme = useAppearanceStore((state) => state.settings?.theme);

  useEffect(() => {
    const preventNativeContextMenu = (event: MouseEvent) => event.preventDefault();
    window.addEventListener("contextmenu", preventNativeContextMenu);
    return () => window.removeEventListener("contextmenu", preventNativeContextMenu);
  }, []);

  useEffect(() => {
    const navigationElement = navigationRef.current;
    if (!navigationElement) return;

    const handleWheel = (event: WheelEvent) => {
      if (
        event.ctrlKey ||
        navigationElement.scrollWidth <= navigationElement.clientWidth
      ) {
        return;
      }

      const delta =
        Math.abs(event.deltaX) > Math.abs(event.deltaY)
          ? event.deltaX
          : event.deltaY;
      if (delta === 0) return;

      const normalizedDelta =
        event.deltaMode === WheelEvent.DOM_DELTA_LINE
          ? delta * 16
          : event.deltaMode === WheelEvent.DOM_DELTA_PAGE
            ? delta * navigationElement.clientWidth
            : delta;
      event.preventDefault();
      navigationElement.scrollLeft += normalizedDelta;
    };

    navigationElement.addEventListener("wheel", handleWheel, { passive: false });
    return () => navigationElement.removeEventListener("wheel", handleWheel);
  }, [screen]);

  useEffect(() => {
    if (!deleteAccountDialogOpen) return;

    const handleDialogKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setDeleteAccountDialogOpen(false);
      }
    };
    window.addEventListener("keydown", handleDialogKeyDown);
    return () => window.removeEventListener("keydown", handleDialogKeyDown);
  }, [deleteAccountDialogOpen]);

  const updateAccounts = useCallback(
    (response: AccountsResponse) => {
      useAppStore.getState().setAccountsResponse(response);
      void i18n.changeLanguage(response.language);
    },
    [i18n],
  );

  const acceptLogin = useCallback((response: NativeLoginResponse) => {
    setLoginResult(response);
    setAuthError(null);
    setAddingAccount(false);
    accountBeforeAdding.current = null;
    setScreen(response.roles.length > 1 ? "roles" : "main");
  }, []);

  const restoreAccount = useCallback(
    async (id: string) => {
      const currentRestore = restoreInFlight.current.get(id);
      if (currentRestore) {
        await currentRestore;
        return;
      }

      const restore = (async () => {
        setBusy(true);
        setAuthError(null);
        setScreen("restoring");

        try {
          acceptLogin(await loginNativeAccount(id));
        } catch (error) {
          const code = classifyAuthError(error);
          setScreen("login");
          setAuthError(code === "credentialsMissing" ? null : code);
        } finally {
          setBusy(false);
        }
      })();
      restoreInFlight.current.set(id, restore);
      try {
        await restore;
      } finally {
        if (restoreInFlight.current.get(id) === restore) {
          restoreInFlight.current.delete(id);
        }
      }
    },
    [acceptLogin],
  );

  useEffect(() => {
    let disposed = false;
    let unlistenAccounts: UnlistenFn | undefined;
    let unlistenRestored: UnlistenFn | undefined;

    const initialize = async () => {
      const store = useAppStore.getState();
      store.setLoading(true);
      store.setError(null);

      if (!isDesktopApp()) {
        store.setBridgeReady(false);
        store.setLoading(false);
        if (!disposed) setScreen("notice");
        return;
      }

      try {
        unlistenAccounts = await listen<AccountsResponse>(
          "account-changed",
          (event) => {
            const response = event.payload;
            try {
              clearRemovedAttendanceStorage(
                window.localStorage,
                response.accounts.map((account) => account.id),
              );
            } catch (error) {
              console.error(
                "Could not clear removed-account attendance data.",
                error,
              );
            }
            try {
              clearRemovedMessageAnnotations(
                window.localStorage,
                response.accounts.map((account) => account.id),
              );
            } catch (error) {
              console.error("Could not clear removed-account message annotations.", error);
            }
            updateAccounts(response);
            if (!response.noticeAcknowledged) {
              setScreen("notice");
            } else if (response.activeId) {
              void restoreAccount(response.activeId);
            } else {
              setScreen("login");
            }
          },
        );
        if (disposed) {
          unlistenAccounts();
          return;
        }
        unlistenRestored = await listen<string>(
          "native-session-restored",
          (event) => {
            const state = useAppStore.getState();
            if (
              state.noticeAcknowledged &&
              state.activeId === event.payload
            ) {
              void restoreAccount(event.payload);
            }
          },
        );
        if (disposed) {
          unlistenAccounts();
          unlistenRestored();
          return;
        }

        const [response, appVersion, updatePreferences] = await Promise.all([
          getAccounts(),
          getVersion(),
          getUpdatePreferences(),
        ]);
        if (disposed) return;

        store.setBridgeReady(true);
        try {
          clearRemovedAttendanceStorage(
            window.localStorage,
            response.accounts.map((account) => account.id),
          );
        } catch (error) {
          console.error(
            "Could not clear removed-account attendance data.",
            error,
          );
        }
        try {
          clearRemovedMessageAnnotations(
            window.localStorage,
            response.accounts.map((account) => account.id),
          );
        } catch (error) {
          console.error("Could not clear removed-account message annotations.", error);
        }
        updateAccounts(response);
        setVersion(appVersion);
        if (updatePreferences.checkOnStartup) {
          const startupCheck =
            startupCheckPromise.current ?? checkForUpdates();
          startupCheckPromise.current = startupCheck;
          setStartupUpdateStatus("checking");
          void startupCheck
            .then((update) => {
              if (disposed) return;
              setStartupUpdate(update);
              setStartupUpdateStatus(update ? "available" : "idle");
            })
            .catch((error) => {
              if (disposed) return;
              setStartupUpdateError(errorMessage(error));
              setStartupUpdateStatus("error");
            });
        }
        if (!response.noticeAcknowledged) {
          setScreen("notice");
        } else if (response.activeId) {
          void restoreAccount(response.activeId);
        } else {
          setScreen("login");
        }
      } catch (error) {
        if (!disposed) {
          setStartupError(errorMessage(error));
          setScreen("startup-error");
        }
      }
    };

    void initialize();
    return () => {
      disposed = true;
      unlistenAccounts?.();
      unlistenRestored?.();
    };
  }, [restoreAccount, updateAccounts]);

  useEffect(() => {
    if (screen === "main" && activeId && isDesktopApp()) {
      void useAppearanceStore.getState().load(activeId);
    }
  }, [screen, activeId]);

  const changeLanguage = async (nextLanguage: Language) => {
    useAppStore.getState().setLanguage(nextLanguage);
    await i18n.changeLanguage(nextLanguage);

    if (!isDesktopApp()) return;
    try {
      updateAccounts(await setLanguage(nextLanguage));
    } catch {
      setStartupError(t("languageSaveFailure"));
    }
  };

  const continueNotice = async () => {
    setNoticeError(false);
    setBusy(true);
    if (!isDesktopApp()) {
      setScreen("login");
      setBusy(false);
      return;
    }

    try {
      const response = await acknowledgeNotice();
      updateAccounts(response);
      if (response.activeId) {
        await restoreAccount(response.activeId);
      } else {
        setScreen("login");
      }
    } catch {
      setNoticeError(true);
    } finally {
      setBusy(false);
    }
  };

  const submitLogin = async (values: {
    school: { name: string; url: string };
    label: string;
    username: string;
    password: string;
    rememberMe: boolean;
  }) => {
    setAuthError(null);
    if (!isDesktopApp()) {
      setAuthError("desktopRequired");
      return;
    }
    if (!navigator.onLine) {
      setAuthError("networkFailure");
      return;
    }

    setBusy(true);
    try {
      const current = useAppStore.getState();
      const activeAccount = current.accounts.find(
        (account) => account.id === current.activeId,
      );
      let account: WilmaAccount;

      if (
        !forceNewAccount &&
        activeAccount?.url === values.school.url
      ) {
        account = activeAccount;
      } else {
        try {
          account = await addAccount(values.label, values.school.url);
        } catch {
          setAuthError("accountSaveFailure");
          return;
        }
        const updatedState = useAppStore.getState();
        updateAccounts({
          accounts: [...updatedState.accounts, account],
          activeId: account.id,
          language: updatedState.language,
          noticeAcknowledged: updatedState.noticeAcknowledged,
        });
        setForceNewAccount(false);
      }

      acceptLogin(
        await authenticateNativeAccount(
          account.id,
          values.username,
          values.password,
          values.rememberMe,
        ),
      );
    } catch (error) {
      const code = classifyAuthError(error);
      setAuthError(code === "credentialsMissing" ? null : code);
    } finally {
      setBusy(false);
    }
  };

  const chooseRole = async (roleIndex: number) => {
    const accountId = useAppStore.getState().activeId;
    if (!accountId) {
      setAuthError("unexpectedLoginFailure");
      return;
    }

    setBusy(true);
    setAuthError(null);
    try {
      const response = await setNativeRole(accountId, roleIndex);
      setLoginResult(response);
      setScreen("main");
    } catch (error) {
      const code = classifyAuthError(error);
      if (code === "credentialsMissing") {
        setScreen("login");
        setAuthError(null);
      } else {
        setAuthError(code);
      }
    } finally {
      setBusy(false);
    }
  };

  const switchAccount = useCallback(
    async (id: string) => {
      try {
        const response = await selectAccount(id);
        updateAccounts(response);
        await restoreAccount(id);
      } catch (error) {
        const code = classifyAuthError(error);
        setAuthError(code === "credentialsMissing" ? null : code);
        setScreen("login");
      }
    },
    [restoreAccount, updateAccounts],
  );

  const neverShowMessageReadNotice = () => {
    try {
      window.localStorage.setItem(MESSAGE_READ_NOTICE_STORAGE_KEY, "true");
      setMessageReadNoticePreference({ disabled: true, error: false });
      return true;
    } catch (error) {
      console.error("Could not save the message-read notice preference.", error);
      setMessageReadNoticePreference({ disabled: false, error: true });
      return false;
    }
  };

  const cancelAddingAccount = () => {
    const previousAccountId = accountBeforeAdding.current;
    accountBeforeAdding.current = null;
    setForceNewAccount(false);
    setAddingAccount(false);
    setAuthError(null);

    if (
      previousAccountId &&
      useAppStore.getState().activeId !== previousAccountId
    ) {
      void switchAccount(previousAccountId);
      return;
    }

    setScreen("main");
  };

  const deleteActiveAccount = async () => {
    if (!activeId || busy) return;

    setDeleteAccountDialogOpen(false);
    setBusy(true);
    try {
      const response = await removeAccount(activeId);
      updateAccounts(response);
      setLoginResult(null);
      setAuthError(null);
      setForceNewAccount(false);
      setAddingAccount(false);
      accountBeforeAdding.current = null;
      if (response.activeId) {
        await restoreAccount(response.activeId);
      } else {
        setScreen("login");
      }
    } catch (error) {
      setStartupError(errorMessage(error));
    } finally {
      setBusy(false);
    }
  };

  useEffect(() => {
    if (!isDesktopApp()) return;

    const handleShortcut = (event: KeyboardEvent) => {
      if (event.key === "F11" && !event.ctrlKey && !event.altKey) {
        event.preventDefault();
        void getCurrentWindow()
          .isFullscreen()
          .then((fullscreen) => getCurrentWindow().setFullscreen(!fullscreen))
          .catch((error) => setStartupError(errorMessage(error)));
        return;
      }

      if (!event.ctrlKey || event.altKey || event.metaKey) return;
      if (event.key === "Tab" && accounts.length > 0) {
        event.preventDefault();
        const currentIndex = accounts.findIndex((account) => account.id === activeId);
        const nextIndex = (currentIndex + 1) % accounts.length;
        void switchAccount(accounts[nextIndex].id);
        return;
      }

      const accountIndex = Number(event.key) - 1;
      if (accountIndex >= 0 && accountIndex < Math.min(accounts.length, 9)) {
        event.preventDefault();
        void switchAccount(accounts[accountIndex].id);
      }
    };

    window.addEventListener("keydown", handleShortcut);
    return () => window.removeEventListener("keydown", handleShortcut);
  }, [accounts, activeId, switchAccount]);

  const toggleTheme = () => {
    const activeTheme =
      document.documentElement.dataset.theme ??
      (window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light");
    const nextTheme: ThemeMode = activeTheme === "dark" ? "light" : "dark";
    useAppStore.getState().setThemeMode(nextTheme);
    const settings = useAppearanceStore.getState().settings;
    if (settings) {
      useAppearanceStore.getState().updateSettings({
        ...settings,
        theme: nextTheme,
      });
    }
  };

  const installStartupUpdate = async () => {
    if (!startupUpdate) return;
    setStartupUpdateStatus("installing");
    setStartupUpdateError("");
    try {
      await installUpdate(startupUpdate.version);
    } catch (error) {
      setStartupUpdateError(errorMessage(error));
      setStartupUpdateStatus("error");
    }
  };

  const activeAccount = accounts.find((account) => account.id === activeId);

  if (screen === "loading") {
    return <LoadingScreen language={language} onLanguageChange={changeLanguage} />;
  }
  if (screen === "notice") {
    return (
      <NoticeScreen
        language={language}
        onLanguageChange={changeLanguage}
        busy={busy}
        error={noticeError ? t("noticeSaveFailure") : null}
        onContinue={() => void continueNotice()}
      />
    );
  }
  if (screen === "notice-review") {
    return (
      <NoticeScreen
        language={language}
        onLanguageChange={changeLanguage}
        reviewOnly
        onContinue={() => setScreen("main")}
      />
    );
  }
  if (screen === "restoring") {
    return <RestoringScreen language={language} onLanguageChange={changeLanguage} />;
  }
  if (screen === "login") {
    return (
      <LoginScreen
        language={language}
        onLanguageChange={changeLanguage}
        initialAccount={forceNewAccount ? undefined : activeAccount}
        busy={busy}
        error={authError}
        onBack={addingAccount ? cancelAddingAccount : undefined}
        onSubmit={(values) => void submitLogin(values)}
      />
    );
  }
  if (screen === "roles" && loginResult) {
    return (
      <RoleScreen
        language={language}
        onLanguageChange={changeLanguage}
        login={loginResult}
        busy={busy}
        error={authError}
        onChoose={(index) => void chooseRole(index)}
      />
    );
  }
  if (screen === "startup-error") {
    return (
      <main className="auth-page">
        <WindowTitleBar />
        <section className="auth-card" role="alert">
          <h1>{t("startupError")}</h1>
          <details><summary>{t("details")}</summary><code>{startupError}</code></details>
          <button className="primary-button auth-submit" onClick={() => window.location.reload()}>
            {t("retry")}
          </button>
        </section>
      </main>
    );
  }

  const currentPage =
    navigation.find((item) => item.path === location.pathname)?.id ?? "home";

  return (
    <div className="app-frame">
      <WindowTitleBar />
      <header className="topbar">
        <div className="topbar-brand" aria-label={t("appName")}>
          <span className="brand-mark">W</span>
          <span className="brand-name">{t("appName")}</span>
        </div>

        <nav
          ref={navigationRef}
          className="topbar-navigation"
          aria-label={t("appName")}
        >
          {navigation.map(({ id, icon: Icon }) => (
            <button
              className="topbar-link"
              type="button"
              onClick={() => navigate(navigation.find((item) => item.id === id)?.path ?? "/")}
              key={id}
              aria-current={currentPage === id ? "page" : undefined}
              title={t(`nav.${id}`)}
            >
              <Icon size={15} strokeWidth={1.8} aria-hidden="true" />
              <span>{t(`nav.${id}`)}</span>
            </button>
          ))}
        </nav>

        <div className="topbar-actions">
          <label className="language-picker">
            <Languages size={15} aria-hidden="true" />
            <span className="visually-hidden">{t("language")}</span>
            <select
              value={language}
              onChange={(event) =>
                void changeLanguage(event.target.value as Language)
              }
              aria-label={t("language")}
            >
              <option value="en">EN</option>
              <option value="fi">FI</option>
              <option value="sv">SV</option>
            </select>
          </label>
          <button
            className="theme-toggle"
            type="button"
            onClick={toggleTheme}
            aria-label={`${t("theme")}: ${t(savedTheme ?? themeMode)}`}
            title={`${t("theme")}: ${t(savedTheme ?? themeMode)}`}
          >
            {(savedTheme ?? themeMode) === "dark" ? (
              <Moon size={16} aria-hidden="true" />
            ) : (
              <Sun size={16} aria-hidden="true" />
            )}
          </button>

          <details className="account-menu">
            <summary className="account-chip">
              <span className="account-dot is-ready" />
              <span>{activeAccount?.label ?? t("accountMenu")}</span>
            </summary>
            <div className="account-menu-popover">
              <p>{t("switchAccount")}</p>
              {accounts.map((account) => (
                <button
                  type="button"
                  key={account.id}
                  disabled={account.id === activeId}
                  onClick={() => void switchAccount(account.id)}
                >
                  {account.label}
                </button>
              ))}
              <button
                type="button"
                onClick={() => {
                  accountBeforeAdding.current = activeId;
                  setForceNewAccount(true);
                  setAddingAccount(true);
                  setAuthError(null);
                  setScreen("login");
                }}
              >
                + {t("addAnotherAccount")}
              </button>
              <button type="button" onClick={() => setScreen("notice-review")}>
                {t("viewNotice")}
              </button>
              <button
                className="account-menu-logout"
                type="button"
                disabled={busy}
                onClick={() => setDeleteAccountDialogOpen(true)}
              >
                {t("deleteAccount")}
              </button>
            </div>
          </details>
        </div>
      </header>

      {startupError ? (
        <div className="error-banner" role="alert">
          <span>{startupError}</span>
          <button type="button" onClick={() => setStartupError("")}>{t("dismiss")}</button>
        </div>
      ) : null}
      {startupUpdateStatus === "available" && startupUpdate ? (
        <div className="startup-update-banner" role="status">
          <span>{t("updateAvailable", { version: startupUpdate.version })}</span>
          <button
            className="primary-button"
            type="button"
            onClick={() => void installStartupUpdate()}
          >
            {t("installUpdate", { version: startupUpdate.version })}
          </button>
          <button
            className="secondary-button"
            type="button"
            onClick={() => {
              setStartupUpdate(null);
              setStartupUpdateStatus("idle");
            }}
          >
            {t("dismiss")}
          </button>
        </div>
      ) : null}
      {startupUpdateStatus === "checking" ? (
        <div className="startup-update-banner" role="status">
          <span>{t("checkingForUpdates")}</span>
        </div>
      ) : null}
      {startupUpdateStatus === "error" ? (
        <div className="error-banner" role="alert">
          <span>
            {t(startupUpdate ? "updateError" : "automaticUpdateCheckFailed")}
          </span>
          <details>
            <summary>{t("details")}</summary>
            <code>{startupUpdateError}</code>
          </details>
          {startupUpdate ? (
            <button
              className="primary-button"
              type="button"
              onClick={() => void installStartupUpdate()}
            >
              {t("installUpdate", { version: startupUpdate.version })}
            </button>
          ) : null}
          <button
            type="button"
            onClick={() => {
              setStartupUpdateError("");
              setStartupUpdateStatus("idle");
            }}
          >
            {t("dismiss")}
          </button>
        </div>
      ) : null}

      <main className="main-content">
        <div className="content-heading">
          <div>
            <p className="eyebrow">{t("tagline")}</p>
            <h1>{currentPage === "home" ? t("homeTitle") : t(`nav.${currentPage}`)}</h1>
            {currentPage === "home" ? (
              <p className="heading-description">{t("homeDescription")}</p>
            ) : null}
          </div>
        </div>
        <Routes>
          <Route
            path="/"
            element={<Dashboard onNavigate={(path) => navigate(path)} />}
          />
          {navigation.slice(1).map(({ id, path }) => (
            <Route
              key={id}
              path={path}
              element={
                id === "settings" ? (
                  <SettingsPage
                    onViewNotice={() => setScreen("notice-review")}
                    version={version}
                  />
                ) : id === "schedule" ? (
                  <Suspense fallback={<div className="coming-soon-card">{t("schedule.loading")}</div>}>
                    <SchedulePage accountId={activeId} />
                  </Suspense>
                ) : id === "messages" ? (
                  <Suspense fallback={<div className="coming-soon-card">{t("messages.loading")}</div>}>
                    <MessagesPage
                      accountId={activeId}
                      schoolUrl={activeAccount?.url ?? null}
                      readNoticeDisabled={messageReadNoticePreference.disabled}
                      noticePreferenceError={messageReadNoticePreference.error}
                      onNeverShowReadNotice={neverShowMessageReadNotice}
                    />
                  </Suspense>
                ) : id === "attendance" ? (
                  <Suspense fallback={<div className="coming-soon-card">{t("attendance.loading")}</div>}>
                    <AttendancePage accountId={activeId} />
                  </Suspense>
                ) : isSchoolDataKind(id) ? (
                  <Suspense fallback={<div className="coming-soon-card">{t("schoolData.loading")}</div>}>
                    <SchoolDataPage
                      key={id}
                      accountId={activeId}
                      kind={id}
                      schoolUrl={activeAccount?.url ?? null}
                    />
                  </Suspense>
                ) : <Navigate to="/" replace />
              }
            />
          ))}
          <Route path="*" element={<Navigate to="/" replace />} />
        </Routes>
      </main>

      <footer className="app-footer">
        <span>{t("footer")}</span>
        <span>{version ? `v${version}` : ""}</span>
      </footer>

      {deleteAccountDialogOpen ? (
        <div className="message-dialog-backdrop">
          <section
            className="message-dialog"
            role="alertdialog"
            aria-modal="true"
            aria-labelledby="delete-account-title"
            aria-describedby="delete-account-description"
          >
            <p className="eyebrow">{activeAccount?.label ?? t("accountMenu")}</p>
            <h2 id="delete-account-title">{t("deleteAccountTitle")}</h2>
            <p id="delete-account-description">{t("deleteAccountConfirmation")}</p>
            <div className="message-dialog-actions">
              <button
                className="secondary-button"
                type="button"
                autoFocus
                onClick={() => setDeleteAccountDialogOpen(false)}
              >
                {t("cancelDeletion")}
              </button>
              <button
                className="secondary-button danger-button"
                type="button"
                disabled={busy}
                onClick={() => void deleteActiveAccount()}
              >
                {t("deleteAccount")}
              </button>
            </div>
          </section>
        </div>
      ) : null}
    </div>
  );
}

function SettingsPage({
  onViewNotice,
  version,
}: {
  onViewNotice: () => void;
  version: string;
}) {
  const { t } = useTranslation();
  const [section, setSection] = useState<
    "appearance" | "notifications" | "updates" | "about"
  >("appearance");
  const sections = ["appearance", "notifications", "updates", "about"] as const;

  return (
    <div className="settings-page">
      <div className="settings-tabs" role="tablist" aria-label={t("nav.settings")}>
        {sections.map((item) => (
          <button
            type="button"
            role="tab"
            id={`settings-tab-${item}`}
            aria-controls={`settings-panel-${item}`}
            aria-selected={section === item}
            onClick={() => setSection(item)}
            key={item}
          >
            {t(`settings${item[0].toUpperCase()}${item.slice(1)}`)}
          </button>
        ))}
      </div>
      {section === "appearance" ? (
        <div
          id="settings-panel-appearance"
          role="tabpanel"
          aria-labelledby="settings-tab-appearance"
        >
          <AppearanceEditor />
        </div>
      ) : section === "notifications" ? (
        <NotificationSettingsPanel />
      ) : section === "updates" ? (
        <UpdateSettingsPanel version={version} />
      ) : (
        <section
          className="settings-about"
          id="settings-panel-about"
          role="tabpanel"
          aria-labelledby="settings-tab-about"
        >
          <p className="eyebrow">{t("aboutSection")}</p>
          <h2>{t("aboutTitle")}</h2>
          <p>{t("aboutDescription")}</p>
          <div className="settings-about-meta">
            <div>
              <span>{t("settingsVersion")}</span>
              <strong>{version ? `v${version}` : t("notAvailable")}</strong>
            </div>
            <div>
              <span>{t("settingsPrivacyTitle")}</span>
              <strong>{t("settingsPrivacyDescription")}</strong>
            </div>
          </div>
          <button className="secondary-button" type="button" onClick={onViewNotice}>
            {t("viewNotice")}
          </button>
        </section>
      )}
    </div>
  );
}

function NotificationSettingsPanel() {
  const { t } = useTranslation();
  const [settings, setSettings] = useState<NotificationSettings | null>(null);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const [reloadKey, setReloadKey] = useState(0);

  useEffect(() => {
    let active = true;
    let unlisten: UnlistenFn | undefined;
    const load = async () => {
      setLoading(true);
      setError("");
      try {
        const response = await getNotificationSettings();
        if (active) setSettings(response);
      } catch (reason) {
        if (active) setError(errorMessage(reason));
      } finally {
        if (active) setLoading(false);
      }
    };

    void load();
    void listen("notification-settings-updated", () => void load()).then((stop) => {
      if (active) unlisten = stop;
      else stop();
    }).catch((reason: unknown) => {
      if (active) setError(errorMessage(reason));
    });

    return () => {
      active = false;
      unlisten?.();
    };
  }, [reloadKey]);

  const save = async (next: NotificationSettings) => {
    if (!settings || saving) return;
    const previous = settings;
    const input: NotificationSettingsInput = {
      messagesEnabled: next.messagesEnabled,
      minimizeToTray: next.minimizeToTray,
      startWithWindows: next.startWithWindows,
      quietHoursEnabled: next.quietHoursEnabled,
      quietHoursStart: next.quietHoursStart,
      quietHoursEnd: next.quietHoursEnd,
      paused: next.paused,
      accountEnabled: Object.fromEntries(
        next.accounts.map((account) => [account.id, account.enabled]),
      ),
    };
    setSettings(next);
    setSaving(true);
    setError("");
    try {
      setSettings(await persistNotificationSettings(input));
    } catch (reason) {
      setSettings(previous);
      setError(errorMessage(reason));
    } finally {
      setSaving(false);
    }
  };

  const update = (patch: Partial<NotificationSettings>) => {
    if (!settings) return;
    void save({ ...settings, ...patch });
  };

  const updateAccount = (id: string, enabled: boolean) => {
    if (!settings) return;
    void save({
      ...settings,
      accounts: settings.accounts.map((account) =>
        account.id === id ? { ...account, enabled } : account,
      ),
    });
  };

  return (
    <section
      className="settings-preferences"
      id="settings-panel-notifications"
      role="tabpanel"
      aria-labelledby="settings-tab-notifications"
    >
      <header>
        <p className="eyebrow">{t("settingsNotifications")}</p>
        <h2>{t("notificationSettingsTitle")}</h2>
        <p>{t("notificationSettingsDescription")}</p>
      </header>
      {loading ? <p role="status">{t("notificationSettingsLoading")}</p> : null}
      {error ? (
        <section className="settings-error" role="alert">
          <p>{t("notificationSettingsError")}</p>
          <p>{error}</p>
          <button
            type="button"
            className="secondary-button"
            onClick={() => setReloadKey((value) => value + 1)}
          >
            {t("retry")}
          </button>
        </section>
      ) : null}
      {settings ? (
        <div className="settings-preferences-content">
          <label className="settings-preference-row">
            <input
              type="checkbox"
              checked={settings.messagesEnabled}
              disabled={saving}
              onChange={(event) => update({ messagesEnabled: event.target.checked })}
            />
            <span>
              <strong>{t("messageNotifications")}</strong>
              <small>{t("messageNotificationsHelp")}</small>
            </span>
          </label>
          <label className="settings-preference-row">
            <input
              type="checkbox"
              checked={settings.paused}
              disabled={saving}
              onChange={(event) => update({ paused: event.target.checked })}
            />
            <span>
              <strong>{t("pauseNotifications")}</strong>
              <small>{t("pauseNotificationsHelp")}</small>
            </span>
          </label>
          <label className="settings-preference-row">
            <input
              type="checkbox"
              checked={settings.minimizeToTray}
              disabled={saving}
              onChange={(event) => update({ minimizeToTray: event.target.checked })}
            />
            <span>
              <strong>{t("minimizeToTray")}</strong>
              <small>{t("minimizeToTrayHelp")}</small>
            </span>
          </label>
          <label className="settings-preference-row">
            <input
              type="checkbox"
              checked={settings.startWithWindows}
              disabled={saving}
              onChange={(event) => update({ startWithWindows: event.target.checked })}
            />
            <span>
              <strong>{t("startWithWindows")}</strong>
              <small>{t("startWithWindowsHelp")}</small>
            </span>
          </label>
          <label className="settings-preference-row">
            <input
              type="checkbox"
              checked={settings.quietHoursEnabled}
              disabled={saving}
              onChange={(event) => update({ quietHoursEnabled: event.target.checked })}
            />
            <span>
              <strong>{t("quietHours")}</strong>
              <small>{t("quietHoursHelp")}</small>
            </span>
          </label>
          {settings.quietHoursEnabled ? (
            <div className="settings-hours">
              <label>
                <span>{t("quietHoursStart")}</span>
                <input
                  type="time"
                  value={settings.quietHoursStart}
                  disabled={saving}
                  onChange={(event) => update({ quietHoursStart: event.target.value })}
                />
              </label>
              <label>
                <span>{t("quietHoursEnd")}</span>
                <input
                  type="time"
                  value={settings.quietHoursEnd}
                  disabled={saving}
                  onChange={(event) => update({ quietHoursEnd: event.target.value })}
                />
              </label>
            </div>
          ) : null}
          {settings.accounts.length ? (
            <div className="settings-account-notifications">
              <h3>{t("accountNotifications")}</h3>
              {settings.accounts.map((account) => (
                <label className="settings-preference-row" key={account.id}>
                  <input
                    type="checkbox"
                    checked={account.enabled}
                    disabled={saving}
                    onChange={(event) => updateAccount(account.id, event.target.checked)}
                  />
                  <span><strong>{account.label}</strong></span>
                </label>
              ))}
            </div>
          ) : null}
          {saving ? <p role="status">{t("notificationSettingsSaving")}</p> : null}
        </div>
      ) : null}
    </section>
  );
}

function UpdateSettingsPanel({ version }: { version: string }) {
  const { t } = useTranslation();
  const [update, setUpdate] = useState<UpdateInfo | null>(null);
  const [preferences, setPreferences] = useState<UpdatePreferences | null>(null);
  const [status, setStatus] = useState<
    "idle" | "checking" | "current" | "available" | "installing" | "error"
  >("idle");
  const [error, setError] = useState("");
  const [preferenceError, setPreferenceError] = useState("");
  const [savingPreference, setSavingPreference] = useState(false);

  useEffect(() => {
    let disposed = false;
    void getUpdatePreferences()
      .then((result) => {
        if (!disposed) setPreferences(result);
      })
      .catch((reason) => {
        if (!disposed) setPreferenceError(errorMessage(reason));
      });
    return () => {
      disposed = true;
    };
  }, []);

  const toggleStartupCheck = async (enabled: boolean) => {
    setSavingPreference(true);
    setPreferenceError("");
    try {
      setPreferences(await setUpdateCheckOnStartup(enabled));
    } catch (reason) {
      setPreferenceError(errorMessage(reason));
    } finally {
      setSavingPreference(false);
    }
  };

  const check = async () => {
    setStatus("checking");
    setError("");
    setUpdate(null);
    try {
      const result = await checkForUpdates();
      setUpdate(result);
      setStatus(result ? "available" : "current");
    } catch (reason) {
      setError(errorMessage(reason));
      setStatus("error");
    }
  };

  const install = async () => {
    if (!update) return;
    setStatus("installing");
    setError("");
    try {
      await installUpdate(update.version);
    } catch (reason) {
      setError(errorMessage(reason));
      setStatus("error");
    }
  };

  return (
    <section
      className="settings-preferences"
      id="settings-panel-updates"
      role="tabpanel"
      aria-labelledby="settings-tab-updates"
    >
      <header>
        <p className="eyebrow">{t("settingsUpdates")}</p>
        <h2>{t("updateSettingsTitle")}</h2>
        <p>{t("updateSettingsDescription")}</p>
      </header>
      <div className="settings-update-version">
        <span>{t("settingsVersion")}</span>
        <strong>{version ? `v${version}` : t("notAvailable")}</strong>
      </div>
      <label className="settings-preference-row">
        <input
          type="checkbox"
          checked={preferences?.checkOnStartup ?? false}
          disabled={!preferences || savingPreference}
          onChange={(event) => void toggleStartupCheck(event.target.checked)}
        />
        <span>
          <strong>{t("checkUpdatesOnStartup")}</strong>
          <small>{t("checkUpdatesOnStartupHelp")}</small>
        </span>
      </label>
      {savingPreference ? <p role="status">{t("notificationSettingsSaving")}</p> : null}
      {preferenceError ? (
        <section className="settings-error" role="alert">
          <p>{t("updateSettingsSaveError")}</p>
          <p>{preferenceError}</p>
        </section>
      ) : null}
      <div className="settings-update-actions">
        <button
          type="button"
          className="secondary-button"
          onClick={() => void check()}
          disabled={status === "checking" || status === "installing"}
        >
          {status === "checking" ? t("checkingForUpdates") : t("checkForUpdates")}
        </button>
        {status === "available" && update ? (
          <button
            type="button"
            className="primary-button"
            onClick={() => void install()}
          >
            {t("installUpdate", { version: update.version })}
          </button>
        ) : null}
      </div>
      {status === "current" ? <p role="status">{t("noUpdatesAvailable")}</p> : null}
      {status === "available" && update ? (
        <div className="settings-update-available">
          <p role="status">{t("updateAvailable", { version: update.version })}</p>
          {update.notes ? (
            <div className="settings-update-notes">
              <h3>{t("updateNotes")}</h3>
              <p>{update.notes}</p>
            </div>
          ) : null}
        </div>
      ) : null}
      {status === "installing" ? <p role="status">{t("installingUpdate")}</p> : null}
      {status === "error" ? (
        <section className="settings-error" role="alert">
          <p>{t("updateError")}</p>
          <p>{error}</p>
        </section>
      ) : null}
    </section>
  );
}
