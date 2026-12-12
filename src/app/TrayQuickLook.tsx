import { useCallback, useEffect, useMemo, useState } from "react";
import {
  ArrowUpRight,
  Bell,
  BellOff,
  CalendarDays,
  Clock3,
  Mail,
  Power,
  RefreshCw,
  X,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  getTrayPopupData,
  trayPopupAction,
  type TrayPopupAction,
  type TrayPopupData,
  type TrayQuickLookLesson,
} from "../lib/tauri";

function minutesSinceMidnight(time: string): number {
  const [hours, minutes] = time.split(":").map(Number);
  return hours * 60 + minutes;
}

function formatTime(time: string): string {
  return time.slice(0, 5);
}

function formatDuration(minutes: number): string {
  const hours = Math.floor(minutes / 60);
  const remainingMinutes = minutes % 60;
  return hours > 0
    ? `${hours}h ${remainingMinutes}m`
    : `${remainingMinutes}m`;
}

function remainingLessons(
  lessons: TrayQuickLookLesson[],
  now: number,
): TrayQuickLookLesson[] {
  return lessons.filter((lesson) => minutesSinceMidnight(lesson.end) > now);
}

export function TrayQuickLook() {
  const { t, i18n } = useTranslation();
  const [data, setData] = useState<TrayPopupData | null>(null);
  const [error, setError] = useState(false);
  const [busy, setBusy] = useState(false);
  const [now, setNow] = useState(() => new Date());

  const load = useCallback(async () => {
    try {
      const response = await getTrayPopupData();
      setData(response);
      setError(false);
      if (i18n.language !== response.language) {
        await i18n.changeLanguage(response.language);
      }
    } catch (loadError) {
      console.error("Could not load tray quick-look data.", loadError);
      setError(true);
    }
  }, [i18n]);

  useEffect(() => {
    void load();
    const refreshTimer = window.setInterval(() => void load(), 60_000);
    const clockTimer = window.setInterval(() => setNow(new Date()), 30_000);
    return () => {
      window.clearInterval(refreshTimer);
      window.clearInterval(clockTimer);
    };
  }, [load]);

  const todayLessons = useMemo(() => {
    if (!data?.lessons) return null;
    return remainingLessons(
      data.lessons,
      now.getHours() * 60 + now.getMinutes() + now.getSeconds() / 60,
    );
  }, [data?.lessons, now]);

  const nextLesson = useMemo(
    () =>
      todayLessons?.find(
        (lesson) =>
          minutesSinceMidnight(lesson.start) >
          now.getHours() * 60 + now.getMinutes() + now.getSeconds() / 60,
      ),
    [now, todayLessons],
  );

  const countdown = nextLesson
    ? Math.max(
        0,
        Math.ceil(
          minutesSinceMidnight(nextLesson.start) -
            (now.getHours() * 60 + now.getMinutes() + now.getSeconds() / 60),
        ),
      )
    : null;

  const runAction = useCallback(
    async (action: TrayPopupAction) => {
      setBusy(true);
      try {
        await trayPopupAction(action);
        if (
          action.type === "toggleNotifications" ||
          action.type === "toggleMinimizeToTray"
        ) {
          await load();
        }
      } catch (actionError) {
        console.error("Tray quick-look action failed.", actionError);
        setError(true);
      } finally {
        setBusy(false);
      }
    },
    [load],
  );

  return (
    <main className="tray-popup">
      <header className="tray-popup-header">
        <div className="tray-popup-brand">
          <div className="tray-popup-logo" aria-hidden="true">W</div>
          <div className="tray-popup-brand-copy">
            <strong>Wilma Desktop</strong>
            <span>{data?.accounts.find((account) => account.id === data.activeId)?.label ?? t("trayPopup.title")}</span>
          </div>
        </div>
        <button
          className="tray-popup-icon-button tray-popup-close"
          type="button"
          aria-label={t("trayPopup.close")}
          title={t("trayPopup.close")}
          onClick={() => void runAction({ type: "close" })}
        >
          <X size={18} />
        </button>
      </header>

      <section className="tray-popup-overview">
        <div className="tray-popup-section-heading">
          <div>
            <span className="tray-popup-eyebrow">{t("trayPopup.today")}</span>
            <h1>{t("trayPopup.title")}</h1>
          </div>
          <CalendarDays size={20} aria-hidden="true" />
        </div>
        <div className="tray-popup-stats">
          <div className="tray-popup-stat">
            <Mail size={18} aria-hidden="true" />
            <div>
              <span>{t("trayPopup.unreadMessages")}</span>
              <strong>
                {data?.unreadCount == null
                  ? t("trayPopup.unreadUnavailable")
                  : data.unreadCount}
              </strong>
            </div>
          </div>
          <div className="tray-popup-stat tray-popup-next-stat">
            <Clock3 size={18} aria-hidden="true" />
            <div>
              <span>{t("trayPopup.nextLesson")}</span>
              <strong>
                {nextLesson && countdown != null
                  ? t("trayPopup.inTime", {
                      duration: formatDuration(countdown),
                    })
                  : data?.lessons == null
                    ? t("trayPopup.lessonsUnavailable")
                    : t("trayPopup.noNextLesson")}
              </strong>
            </div>
          </div>
        </div>
      </section>

      <section className="tray-popup-lessons">
        <div className="tray-popup-section-title">
          <h2>{t("schedule")}</h2>
          <span>{now.toLocaleDateString(data?.language ?? "en", { weekday: "short", month: "short", day: "numeric" })}</span>
        </div>
        {error ? (
          <div className="tray-popup-inline-error" role="alert">
            <span>{t("trayPopup.loadError")}</span>
            <button type="button" onClick={() => void load()}>
              <RefreshCw size={14} />
              {t("trayPopup.retry")}
            </button>
          </div>
        ) : data == null ? (
          <p className="tray-popup-empty">{t("trayPopup.loading")}</p>
        ) : todayLessons == null ? (
          <p className="tray-popup-empty">{t("trayPopup.lessonsUnavailable")}</p>
        ) : todayLessons.length === 0 ? (
          <p className="tray-popup-empty">{t("trayPopup.noNextLesson")}</p>
        ) : (
          <div className="tray-popup-lesson-list">
            {todayLessons.map((lesson, index) => (
              <article
                className={`tray-popup-lesson${lesson === nextLesson ? " is-next" : ""}`}
                key={`${lesson.start}-${lesson.subject}-${index}`}
              >
                <time>
                  {formatTime(lesson.start)}
                  <span>{formatTime(lesson.end)}</span>
                </time>
                <div className="tray-popup-lesson-detail">
                  <strong>{lesson.subject}</strong>
                  {lesson.rooms.length > 0 && (
                    <span>{lesson.rooms.join(", ")}</span>
                  )}
                </div>
                {lesson === nextLesson && (
                  <span className="tray-popup-next-badge">{t("trayPopup.nextLesson")}</span>
                )}
              </article>
            ))}
          </div>
        )}
      </section>

      <section className="tray-popup-accounts">
        <div className="tray-popup-section-title">
          <h2>{t("trayPopup.accounts")}</h2>
        </div>
        {data?.accounts.length ? (
          <div className="tray-popup-account-list">
            {data.accounts.map((account) => (
              <button
                className={`tray-popup-account${account.id === data.activeId ? " is-active" : ""}`}
                type="button"
                key={account.id}
                disabled={busy || account.id === data.activeId}
                onClick={() =>
                  void runAction({ type: "selectAccount", accountId: account.id })
                }
              >
                <span className="tray-popup-account-dot" aria-hidden="true" />
                <span>{account.label}</span>
                <small>
                  {data.expiredAccountIds.includes(account.id)
                    ? t("trayPopup.signInAgain")
                    : !data.online
                      ? t("trayPopup.offline")
                      : account.id === data.activeId
                        ? t("trayPopup.active")
                        : ""}
                </small>
              </button>
            ))}
          </div>
        ) : (
          <p className="tray-popup-empty">{t("trayPopup.noAccounts")}</p>
        )}
      </section>

      <footer className="tray-popup-footer">
        <div className="tray-popup-settings">
          <button
            type="button"
            disabled={busy}
            onClick={() => void runAction({ type: "toggleNotifications" })}
          >
            {data?.notificationsPaused ? <Bell size={16} /> : <BellOff size={16} />}
            {data?.notificationsPaused
              ? t("trayPopup.resumeNotifications")
              : t("trayPopup.pauseNotifications")}
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={() => void runAction({ type: "toggleMinimizeToTray" })}
          >
            <span className={`tray-popup-switch${data?.minimizeToTray ? " is-on" : ""}`} />
            {t("trayPopup.minimizeToTray")}
          </button>
        </div>
        <div className="tray-popup-actions">
          <button
            className="tray-popup-open"
            type="button"
            disabled={busy}
            onClick={() => void runAction({ type: "open" })}
          >
            {t("trayPopup.openWilma")}
            <ArrowUpRight size={16} />
          </button>
          <button
            className="tray-popup-quit"
            type="button"
            aria-label={t("trayPopup.quit")}
            title={t("trayPopup.quit")}
            disabled={busy}
            onClick={() => void runAction({ type: "quit" })}
          >
            <Power size={17} />
          </button>
        </div>
      </footer>
    </main>
  );
}
