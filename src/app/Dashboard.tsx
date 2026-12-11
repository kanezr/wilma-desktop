import { lazy, Suspense, useCallback, useEffect, useMemo, useState } from "react";
import {
  Activity,
  ArrowUpRight,
  BookOpen,
  CalendarDays,
  ClipboardCheck,
  GraduationCap,
  Mail,
  Megaphone,
} from "lucide-react";
import type { LucideIcon } from "lucide-react";
import type { TFunction } from "i18next";
import { useTranslation } from "react-i18next";
import {
  getNativeAttendance,
  getNativeBulletins,
  getNativeMessages,
  getNativeOverview,
  getNativeSchedule,
  isDesktopApp,
} from "../lib/tauri";
import type {
  WilmaAttendanceReport,
  WilmaBulletin,
  WilmaMessageList,
  WilmaOverview,
  WilmaWeekSchedule,
} from "../lib/tauri";
import { useAppStore } from "./store";
import { useAppearanceStore } from "../theme/appearanceStore";

const SearchPage = lazy(() =>
  import("./SearchPage").then((module) => ({ default: module.SearchPage })),
);

type SummaryData = {
  overview: WilmaOverview | null;
  schedule: WilmaWeekSchedule | null;
  messages: WilmaMessageList | null;
  bulletins: WilmaBulletin[] | null;
  attendance: WilmaAttendanceReport | null;
};

const emptyData: SummaryData = {
  overview: null,
  schedule: null,
  messages: null,
  bulletins: null,
  attendance: null,
};

const defaultTiles = [
  "schedule",
  "messages",
  "homework",
  "exams",
  "grades",
  "attendance",
  "announcements",
  "courses",
];

const descriptors = {
  schedule: { icon: CalendarDays, source: "schedule" },
  messages: { icon: Mail, source: "messages" },
  homework: { icon: BookOpen, source: "overview" },
  exams: { icon: ClipboardCheck, source: "overview" },
  grades: { icon: GraduationCap, source: "overview" },
  attendance: { icon: Activity, source: "attendance" },
  announcements: { icon: Megaphone, source: "bulletins" },
  courses: { icon: BookOpen, source: "overview" },
} satisfies Record<
  "schedule" | "messages" | "homework" | "exams" | "grades" | "attendance" | "announcements" | "courses",
  { icon: LucideIcon; source: keyof SummaryData }
>;

function isTileId(id: string): id is keyof typeof descriptors {
  return Object.prototype.hasOwnProperty.call(descriptors, id);
}

function localDateKey(date: Date): string {
  const year = date.getFullYear();
  const month = String(date.getMonth() + 1).padStart(2, "0");
  const day = String(date.getDate()).padStart(2, "0");
  return `${year}-${month}-${day}`;
}

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function formatTime(value: string): string {
  return value.slice(0, 5);
}

function summaryFor(
  key: keyof typeof descriptors,
  data: SummaryData,
  today: string,
  t: TFunction,
): { value: string; detail: string } {
  if (key === "schedule") {
    const lessons = data.schedule?.lessons
      .filter((lesson) => lesson.date === today)
      .sort((a, b) => a.start.localeCompare(b.start)) ?? [];
    const next = lessons.find((lesson) => lesson.end >= new Date().toTimeString().slice(0, 8))
      ?? lessons.at(0);
    if (!data.schedule) return { value: t("dashboard.waitingForData"), detail: "" };
    if (!next) return { value: t("dashboard.noLessons"), detail: t("dashboard.scheduleToday") };
    const subject = next.groups
      .map((group) => group.caption || group.short_caption)
      .filter(Boolean)
      .join(", ") || t("dashboard.lesson");
    return {
      value: subject,
      detail: `${formatTime(next.start)}–${formatTime(next.end)} · ${t("dashboard.lessonsCount", { count: lessons.length })}`,
    };
  }

  if (key === "messages") {
    if (!data.messages) return { value: t("dashboard.waitingForData"), detail: "" };
    const unread = data.messages.messages.filter((message) => message.Status === 1).length;
    const latest = data.messages.messages[0];
    return {
      value: t("dashboard.unreadCount", { count: unread }),
      detail: latest
        ? t("dashboard.latestMessage", { subject: latest.Subject || t("dashboard.noSubject"), sender: latest.Sender })
        : t("dashboard.noMessages"),
    };
  }

  if (key === "homework") {
    if (!data.overview) return { value: t("dashboard.waitingForData"), detail: "" };
    const homework = data.overview.courses.flatMap((course) => course.homework)
      .filter((item) => item.date >= today)
      .sort((a, b) => a.date.localeCompare(b.date));
    const next = homework[0];
    return {
      value: t("dashboard.homeworkCount", { count: homework.length }),
      detail: next
        ? t("dashboard.nextHomework", { date: next.date, subject: next.subject || next.course })
        : t("dashboard.noUpcomingHomework"),
    };
  }

  if (key === "exams") {
    if (!data.overview) return { value: t("dashboard.waitingForData"), detail: "" };
    const upcoming = data.overview.exams.filter((exam) => exam.date >= today)
      .sort((a, b) => a.date.localeCompare(b.date));
    const next = upcoming[0];
    return {
      value: t("dashboard.examCount", { count: upcoming.length }),
      detail: next
        ? t("dashboard.nextExam", { date: next.date, subject: next.subject || next.course })
        : t("dashboard.noUpcomingExams"),
    };
  }

  if (key === "grades") {
    if (!data.overview) return { value: t("dashboard.waitingForData"), detail: "" };
    const graded = data.overview.exams.filter((exam) => exam.grade || exam.verbal_grade)
      .sort((a, b) => b.date.localeCompare(a.date));
    const latest = graded[0];
    return {
      value: t("dashboard.gradeCount", { count: graded.length }),
      detail: latest
        ? t("dashboard.latestGrade", {
            subject: latest.subject || latest.course,
            grade: latest.grade || latest.verbal_grade,
          })
        : t("dashboard.noGrades"),
    };
  }

  if (key === "attendance") {
    if (!data.attendance) return { value: t("dashboard.waitingForData"), detail: "" };
    const latest = [...data.attendance.marks].sort((a, b) =>
      b.date.localeCompare(a.date),
    )[0];
    return {
      value: t("dashboard.attendanceCount", { count: data.attendance.marks.length }),
      detail: latest
        ? t("dashboard.latestAttendance", {
            date: latest.date,
            mark: latest.mark_type.description || latest.title,
          })
        : t("dashboard.noAttendance"),
    };
  }

  if (key === "announcements") {
    if (!data.bulletins) return { value: t("dashboard.waitingForData"), detail: "" };
    const current = data.bulletins.filter((item) => item.section === "current");
    const latest = current[0] ?? data.bulletins[0];
    return {
      value: t("dashboard.announcementCount", { count: data.bulletins.length }),
      detail: latest?.title ?? t("dashboard.noAnnouncements"),
    };
  }

  if (!data.overview) return { value: t("dashboard.waitingForData"), detail: "" };
  const active = data.overview.courses.filter((course) => course.active);
  return {
    value: t("dashboard.courseCount", { count: active.length }),
    detail: active[0]?.caption || active[0]?.name || t("dashboard.coursesReady"),
  };
}

export function Dashboard({ onNavigate }: { onNavigate: (path: string) => void }) {
  const { t, i18n } = useTranslation();
  const accountId = useAppStore((state) => state.activeId);
  const bridgeReady = useAppStore((state) => state.bridgeReady);
  const tiles = useAppearanceStore((state) => state.settings?.tiles ?? null);
  const [data, setData] = useState<SummaryData>(emptyData);
  const [errors, setErrors] = useState<Partial<Record<keyof SummaryData, string>>>({});
  const [loading, setLoading] = useState(false);

  const load = useCallback(async () => {
    if (!accountId || !bridgeReady || !isDesktopApp()) return;
    setLoading(true);
    const date = localDateKey(new Date());
    const results = await Promise.allSettled([
      getNativeOverview(accountId),
      getNativeSchedule(accountId, date),
      getNativeMessages(accountId, false),
      getNativeBulletins(accountId),
      getNativeAttendance(accountId),
    ]);
    const next: SummaryData = { ...emptyData };
    const nextErrors: Partial<Record<keyof SummaryData, string>> = {};
    const [overview, schedule, messages, bulletins, attendance] = results;
    if (overview.status === "fulfilled") next.overview = overview.value;
    else nextErrors.overview = errorText(overview.reason);
    if (schedule.status === "fulfilled") next.schedule = schedule.value;
    else nextErrors.schedule = errorText(schedule.reason);
    if (messages.status === "fulfilled") next.messages = messages.value;
    else nextErrors.messages = errorText(messages.reason);
    if (bulletins.status === "fulfilled") next.bulletins = bulletins.value;
    else nextErrors.bulletins = errorText(bulletins.reason);
    if (attendance.status === "fulfilled") next.attendance = attendance.value;
    else nextErrors.attendance = errorText(attendance.reason);
    setData(next);
    setErrors(nextErrors);
    setLoading(false);
  }, [accountId, bridgeReady]);

  useEffect(() => {
    setData(emptyData);
    setErrors({});
    void load();
  }, [load]);

  const today = localDateKey(new Date());
  const dateLabel = useMemo(
    () =>
      new Intl.DateTimeFormat(i18n.language, {
        weekday: "long",
        day: "numeric",
        month: "long",
      }).format(new Date()),
    [i18n.language],
  );
  const orderedTiles = (tiles?.length ? tiles : defaultTiles.map((id) => ({
    id,
    visible: true,
    size: "medium" as const,
  }))).filter((tile) => tile.visible);

  const routes: Record<keyof typeof descriptors, string> = {
    schedule: "/schedule",
    messages: "/messages",
    homework: "/homework",
    exams: "/exams",
    grades: "/grades",
    attendance: "/attendance",
    announcements: "/announcements",
    courses: "/courses",
  };

  return (
    <div className="dashboard-page">
      <section className="dashboard-welcome">
        <div>
          <p className="eyebrow">{dateLabel}</p>
          <h2>{t("dashboard.welcome")}</h2>
          <p>{t("dashboard.welcomeDescription")}</p>
        </div>
        <span className="dashboard-local-badge">{t("localOnly")}</span>
      </section>

      {loading && !Object.values(data).some(Boolean) ? (
        <div className="dashboard-grid" aria-busy="true">
          {orderedTiles.map((tile) => (
            <div className="dashboard-skeleton skeleton" key={tile.id} />
          ))}
        </div>
      ) : (
        <section className="dashboard-grid" aria-label={t("tagline")}>
          {orderedTiles.map((tile, index) => {
            if (!isTileId(tile.id)) return null;
            const key = tile.id;
            const { icon: Icon, source } = descriptors[key];
            const summary = summaryFor(key, data, today, t);
            const error = errors[source];
            return (
              <article
                className={`dashboard-tile tile-size-${tile.size} ${index === 0 ? "tile-featured" : ""}`}
                key={key}
                style={{ animationDelay: `${Math.min(index, 6) * 35}ms` }}
              >
                <button
                  type="button"
                  className="dashboard-tile-main"
                  onClick={() => onNavigate(routes[key])}
                >
                  <span className="dashboard-tile-heading">
                    <span className="dashboard-tile-icon">
                      <Icon size={18} strokeWidth={1.8} aria-hidden="true" />
                    </span>
                    <span>{t(`nav.${key}`)}</span>
                    <ArrowUpRight size={15} className="tile-open-icon" aria-hidden="true" />
                  </span>
                  <strong className="dashboard-tile-value">
                    {loading && summary.value === t("dashboard.waitingForData")
                      ? <span className="value-skeleton" />
                      : summary.value}
                  </strong>
                  {summary.detail ? (
                    <span className="dashboard-tile-detail">{summary.detail}</span>
                  ) : null}
                </button>
                {error ? (
                  <div className="tile-error" role="status">
                    <span>{t("dashboard.dataError")}</span>
                    <button
                      type="button"
                      onClick={(event) => {
                        event.stopPropagation();
                        void load();
                      }}
                    >
                      {t("retry")}
                    </button>
                  </div>
                ) : null}
              </article>
            );
          })}
        </section>
      )}
      {!isDesktopApp() ? (
        <p className="browser-preview-note">{t("browserPreviewData")}</p>
      ) : null}
      <Suspense fallback={<div className="coming-soon-card">{t("fullTextSearch.searching")}</div>}>
        <SearchPage accountId={accountId} />
      </Suspense>
    </div>
  );
}
