import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { CSSProperties } from "react";
import {
  CalendarDays,
  ChevronLeft,
  ChevronRight,
  Clock3,
  Copy,
  Download,
  LoaderCircle,
  MapPin,
  Users,
  X,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  getNativeOverview,
  getNativeSchedule,
  isDesktopApp,
  saveCalendar,
} from "../lib/tauri";
import type { WilmaLesson, WilmaWeekSchedule } from "../lib/tauri";
import { buildCalendarIcs } from "../lib/calendarExport";
import { useAppStore } from "./store";

type ViewMode = "week" | "day";
type CalendarExportState = "idle" | "exporting" | "saved" | "failed";

interface PositionedLesson {
  lesson: WilmaLesson;
  start: number;
  end: number;
  lane: number;
  laneCount: number;
  index: number;
}

function dateKey(date: Date): string {
  return [
    date.getFullYear(),
    String(date.getMonth() + 1).padStart(2, "0"),
    String(date.getDate()).padStart(2, "0"),
  ].join("-");
}

function dateFromKey(value: string): Date {
  const [year, month, day] = value.split("-").map(Number);
  return new Date(year, month - 1, day, 12);
}

function addDays(date: Date, count: number): Date {
  const result = new Date(date);
  result.setDate(result.getDate() + count);
  return result;
}

function mondayOf(date: Date): Date {
  const result = new Date(date);
  result.setDate(result.getDate() - ((result.getDay() + 6) % 7));
  result.setHours(12, 0, 0, 0);
  return result;
}

function timeMinutes(value: string): number | null {
  const [hours, minutes] = value.split(":").map(Number);
  if (
    !Number.isInteger(hours) ||
    !Number.isInteger(minutes) ||
    hours < 0 ||
    hours > 23 ||
    minutes < 0 ||
    minutes > 59
  ) {
    return null;
  }
  return hours * 60 + minutes;
}

function formatTime(value: string): string {
  return value.slice(0, 5);
}

function formatDate(value: string, language: string, options: Intl.DateTimeFormatOptions): string {
  return new Intl.DateTimeFormat(language, options).format(dateFromKey(value));
}

function lessonSubject(lesson: WilmaLesson): string {
  return lesson.groups
    .map((group) => group.full_caption || group.caption || group.short_caption)
    .filter(Boolean)
    .join(", ");
}

function stableHue(subject: string): number {
  let hash = 0;
  for (const character of subject) {
    hash = (hash * 31 + (character.codePointAt(0) ?? 0)) >>> 0;
  }
  return hash % 360;
}

function layoutOverlaps(lessons: WilmaLesson[]): PositionedLesson[] {
  const sorted = lessons
    .map((lesson, index) => ({
      lesson,
      index,
      start: timeMinutes(lesson.start),
      end: timeMinutes(lesson.end),
    }))
    .filter(
      (item): item is typeof item & { start: number; end: number } =>
        item.start !== null && item.end !== null && item.end > item.start,
    )
    .sort((a, b) => a.start - b.start || b.end - a.end);
  const positioned: PositionedLesson[] = [];
  let cluster: typeof sorted = [];
  let clusterEnd = -1;

  const flushCluster = () => {
    if (!cluster.length) return;
    const laneEnds: number[] = [];
    const assigned = cluster.map((item) => {
      let lane = laneEnds.findIndex((end) => end <= item.start);
      if (lane === -1) lane = laneEnds.length;
      laneEnds[lane] = item.end;
      return { item, lane };
    });
    for (const { item, lane } of assigned) {
      positioned.push({
        lesson: item.lesson,
        start: item.start,
        end: item.end,
        lane,
        laneCount: laneEnds.length,
        index: item.index,
      });
    }
    cluster = [];
    clusterEnd = -1;
  };

  for (const item of sorted) {
    if (cluster.length && item.start >= clusterEnd) flushCluster();
    cluster.push(item);
    clusterEnd = Math.max(clusterEnd, item.end);
  }
  flushCluster();
  return positioned;
}

function diagnosticCause(error: unknown): string {
  const message =
    typeof error === "string"
      ? error.toLowerCase()
      : error instanceof Error
        ? error.message.toLowerCase()
        : "";
  if (message.includes("http status")) return "Wilma returned an HTTP error";
  if (message.includes("request failed") || message.includes("connection")) {
    return "network request failed";
  }
  if (message.includes("session") || message.includes("not authenticated")) {
    return "Wilma session is unavailable";
  }
  if (message.includes("unexpected response")) return "Wilma returned an unexpected response";
  return "schedule request failed";
}

export function SchedulePage({ accountId }: { accountId: string | null }) {
  const { t, i18n } = useTranslation();
  const bridgeReady = useAppStore((state) => state.bridgeReady);
  const [anchorDate, setAnchorDate] = useState(() => new Date());
  const [view, setView] = useState<ViewMode>("week");
  const [schedule, setSchedule] = useState<WilmaWeekSchedule | null>(null);
  const [selectedLesson, setSelectedLesson] = useState<WilmaLesson | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [loading, setLoading] = useState(false);
  const [copyState, setCopyState] = useState<"idle" | "copied" | "failed">("idle");
  const [calendarExportState, setCalendarExportState] =
    useState<CalendarExportState>("idle");
  const [now, setNow] = useState(() => new Date());
  const requestId = useRef(0);
  const requestedDate = dateKey(anchorDate);

  const load = useCallback(async () => {
    if (!accountId || !bridgeReady || !isDesktopApp()) return;
    const request = ++requestId.current;
    setLoading(true);
    setError(null);
    try {
      const result = await getNativeSchedule(accountId, requestedDate);
      if (request === requestId.current) setSchedule(result);
    } catch (reason) {
      if (request === requestId.current) {
        setSchedule(null);
        setError(reason);
      }
    } finally {
      if (request === requestId.current) setLoading(false);
    }
  }, [accountId, bridgeReady, requestedDate]);

  useEffect(() => {
    setSchedule(null);
    setSelectedLesson(null);
    void load();
    return () => {
      requestId.current += 1;
    };
  }, [load]);

  useEffect(() => {
    const timer = window.setInterval(() => setNow(new Date()), 30_000);
    return () => window.clearInterval(timer);
  }, []);

  const movePeriod = (direction: -1 | 1) => {
    setSelectedLesson(null);
    setAnchorDate((current) => addDays(current, direction * (view === "week" ? 7 : 1)));
  };

  const exportCalendar = async () => {
    if (!accountId || !schedule || calendarExportState === "exporting") return;
    const terms = schedule.terms.filter(
      (term) => term.start_date <= term.end_date,
    );
    if (!terms.length) {
      setCalendarExportState("failed");
      return;
    }

    setCalendarExportState("exporting");
    try {
      const weekDates = new Set<string>();
      for (const term of terms) {
        const termStart = dateFromKey(term.start_date);
        const termEnd = dateFromKey(term.end_date);
        if (Number.isNaN(termStart.getTime()) || Number.isNaN(termEnd.getTime())) continue;
        const lastWeek = mondayOf(termEnd);
        for (
          let week = mondayOf(termStart);
          week <= lastWeek;
          week = addDays(week, 7)
        ) {
          weekDates.add(dateKey(week));
        }
      }
      const dates = [...weekDates].sort();
      if (!dates.length) throw new Error("Wilma did not provide valid term dates.");

      const [overview, schedules] = await Promise.all([
        getNativeOverview(accountId),
        (async () => {
          const weeks: WilmaWeekSchedule[] = [];
          for (let index = 0; index < dates.length; index += 4) {
            const batch = dates.slice(index, index + 4);
            weeks.push(...await Promise.all(
              batch.map((date) => getNativeSchedule(accountId, date)),
            ));
          }
          return weeks;
        })(),
      ]);
      const startDate = terms.reduce(
        (start, term) => term.start_date < start ? term.start_date : start,
        terms[0].start_date,
      );
      const endDate = terms.reduce(
        (end, term) => term.end_date > end ? term.end_date : end,
        terms[0].end_date,
      );
      const lessons = schedules.flatMap((week) =>
        week.lessons.filter(
          (lesson) => lesson.date >= startDate && lesson.date <= endDate,
        ),
      );
      const homework = overview.courses.flatMap((course) => course.homework)
        .filter((item) => item.date >= startDate && item.date <= endDate);
      const exams = overview.exams
        .filter((exam) => exam.date >= startDate && exam.date <= endDate);
      const calendar = buildCalendarIcs({
        lessons,
        exams,
        homework,
        lessonFallback: t("schedule.lesson"),
        examLabel: t("schedule.exam"),
        homeworkLabel: t("schedule.homework"),
      });
      const saved = await saveCalendar(calendar);
      setCalendarExportState(saved ? "saved" : "idle");
    } catch (reason) {
      console.error("Could not export the Wilma calendar.", reason);
      setCalendarExportState("failed");
    }
  };

  const copyDiagnostics = async () => {
    const details = [
      "Wilma Desktop schedule diagnostics",
      "Operation: load weekly schedule",
      `Cause: ${diagnosticCause(error)}`,
      "Schedule contents, account identifiers, and credentials are not included.",
    ].join("\n");
    try {
      await navigator.clipboard.writeText(details);
      setCopyState("copied");
    } catch {
      setCopyState("failed");
    }
  };

  const scheduleWeekStart = schedule?.week_start ?? dateKey(mondayOf(anchorDate));
  const firstDay = dateFromKey(scheduleWeekStart);
  const includesWeekend = Boolean(
    schedule?.lessons.some((lesson) => {
      const day = dateFromKey(lesson.date).getDay();
      return day === 0 || day === 6;
    }),
  );
  const weekDays = Array.from({ length: includesWeekend ? 7 : 5 }, (_, index) => {
    const date = addDays(firstDay, index);
    return { date, key: dateKey(date) };
  });
  const days =
    view === "day"
      ? [{ date: dateFromKey(requestedDate), key: requestedDate }]
      : weekDays;
  const todayKey = dateKey(now);

  const dayLessons = useMemo(() => {
    const result = new Map<string, PositionedLesson[]>();
    for (const day of days) {
      const lessons = schedule?.lessons.filter((lesson) => lesson.date === day.key) ?? [];
      result.set(day.key, layoutOverlaps(lessons));
    }
    return result;
  }, [days, schedule]);

  const allLessons = schedule?.lessons ?? [];
  const validTimes = allLessons
    .map((lesson) => ({
      start: timeMinutes(lesson.start),
      end: timeMinutes(lesson.end),
    }))
    .filter(
      (value): value is { start: number; end: number } =>
        value.start !== null && value.end !== null && value.end > value.start,
    );
  const earliest = validTimes.length ? Math.min(...validTimes.map((value) => value.start)) : 7 * 60;
  const latest = validTimes.length ? Math.max(...validTimes.map((value) => value.end)) : 18 * 60;
  const rangeStart = Math.min(7 * 60, Math.floor(earliest / 60) * 60);
  const rangeEnd = Math.max(18 * 60, Math.ceil(latest / 60) * 60);
  const rangeMinutes = Math.max(60, rangeEnd - rangeStart);
  const gridHeight = (rangeMinutes / 60) * 68;
  const hourMarks = Array.from(
    { length: Math.floor(rangeMinutes / 60) + 1 },
    (_, index) => rangeStart + index * 60,
  );
  const weekEndKey = dateKey(addDays(firstDay, 6));
  const currentTerm = schedule?.terms.find(
    (term) => term.start_date <= weekEndKey && term.end_date >= scheduleWeekStart,
  );
  const nowMinutes = now.getHours() * 60 + now.getMinutes();

  if (!isDesktopApp()) {
    return (
      <p className="browser-preview-note">{t("schedule.desktopRequired")}</p>
    );
  }

  return (
    <section className="schedule-page" aria-label={t("nav.schedule")}>
      <div className="schedule-toolbar">
        <div className="schedule-period">
          <button
            type="button"
            className="schedule-icon-button"
            onClick={() => movePeriod(-1)}
            aria-label={t("schedule.previous")}
            title={t("schedule.previous")}
          >
            <ChevronLeft size={18} aria-hidden="true" />
          </button>
          <div className="schedule-range">
            <strong>
              {view === "day"
                ? formatDate(requestedDate, i18n.language, {
                    weekday: "long",
                    day: "numeric",
                    month: "long",
                    year: "numeric",
                  })
                : `${formatDate(scheduleWeekStart, i18n.language, {
                    day: "numeric",
                    month: "short",
                  })} – ${formatDate(weekEndKey, i18n.language, {
                    day: "numeric",
                    month: "short",
                    year: "numeric",
                  })}`}
            </strong>
            {currentTerm ? <span className="schedule-term">{currentTerm.name}</span> : null}
          </div>
          <button
            type="button"
            className="schedule-icon-button"
            onClick={() => movePeriod(1)}
            aria-label={t("schedule.next")}
            title={t("schedule.next")}
          >
            <ChevronRight size={18} aria-hidden="true" />
          </button>
        </div>

        <div className="schedule-controls">
          <label className="schedule-date-picker">
            <CalendarDays size={15} aria-hidden="true" />
            <span className="visually-hidden">{t("schedule.chooseDate")}</span>
            <input
              type="date"
              value={requestedDate}
              onChange={(event) => {
                if (!event.target.value) return;
                setSelectedLesson(null);
                setAnchorDate(dateFromKey(event.target.value));
              }}
              aria-label={t("schedule.chooseDate")}
            />
          </label>
          <button
            type="button"
            className="secondary-button schedule-today-button"
            onClick={() => {
              setSelectedLesson(null);
              setAnchorDate(new Date());
            }}
          >
            {t("schedule.today")}
          </button>
          <button
            type="button"
            className="secondary-button schedule-today-button"
            onClick={() => void exportCalendar()}
            disabled={!schedule || loading || calendarExportState === "exporting"}
          >
            {calendarExportState === "exporting" ? (
              <LoaderCircle size={15} className="is-spinning" aria-hidden="true" />
            ) : (
              <Download size={15} aria-hidden="true" />
            )}
            {t(calendarExportState === "exporting" ? "schedule.exportingCalendar" : "schedule.exportCalendar")}
          </button>
          <div className="schedule-view-toggle" role="group" aria-label={t("schedule.view")}>
            {(["week", "day"] as const).map((mode) => (
              <button
                type="button"
                key={mode}
                aria-pressed={view === mode}
                className={view === mode ? "is-active" : ""}
                onClick={() => {
                  if (mode === "day" && selectedLesson) {
                    setAnchorDate(dateFromKey(selectedLesson.date));
                  }
                  setView(mode);
                }}
              >
                {t(`schedule.${mode}`)}
              </button>
            ))}
          </div>
        </div>
        {calendarExportState === "saved" ? (
          <p className="schedule-data-note" role="status">{t("schedule.calendarExported")}</p>
        ) : null}
        {calendarExportState === "failed" ? (
          <p className="schedule-error-card" role="alert">{t("schedule.calendarExportFailed")}</p>
        ) : null}
      </div>

      {schedule?.skipped_invalid_lessons ? (
        <p className="schedule-data-note" role="status">
          {t("schedule.skippedLessons", { count: schedule.skipped_invalid_lessons })}
        </p>
      ) : null}

      {error ? (
        <section className="schedule-error-card" role="alert">
          <p>{t("schedule.loadError")}</p>
          <div>
            <button type="button" className="secondary-button" onClick={() => void load()}>
              {t("retry")}
            </button>
            <button
              type="button"
              className="secondary-button"
              onClick={() => void copyDiagnostics()}
            >
              <Copy size={15} aria-hidden="true" />
              {copyState === "copied"
                ? t("schedule.diagnosticsCopied")
                : copyState === "failed"
                  ? t("schedule.diagnosticsCopyFailed")
                  : t("schedule.copyDiagnostics")}
            </button>
          </div>
        </section>
      ) : loading && !schedule ? (
        <div className="schedule-loading" role="status" aria-busy="true">
          <LoaderCircle size={22} className="is-spinning" aria-hidden="true" />
          <span>{t("schedule.loading")}</span>
          <div className="schedule-loading-grid">
            {Array.from({ length: view === "week" ? 5 : 1 }, (_, index) => (
              <div className="schedule-loading-column skeleton" key={index} />
            ))}
          </div>
        </div>
      ) : schedule ? (
        <>
          {allLessons.length === 0 ? (
            <div className="schedule-empty">
              <CalendarDays size={22} aria-hidden="true" />
              <p>{t("schedule.empty")}</p>
            </div>
          ) : null}

          <div className="schedule-grid-scroll">
            <div
              className={`schedule-grid${view === "day" ? " is-day-view" : ""}`}
              style={{ gridTemplateColumns: `58px repeat(${days.length}, minmax(132px, 1fr))` }}
            >
              <div className="schedule-grid-corner">{t("schedule.time")}</div>
              {days.map((day) => (
                <button
                  type="button"
                  className={`schedule-day-heading${day.key === todayKey ? " is-today" : ""}`}
                  key={day.key}
                  onClick={() => {
                    if (view === "week") {
                      setView("day");
                      setAnchorDate(day.date);
                      setSelectedLesson(null);
                    }
                  }}
                  aria-label={formatDate(day.key, i18n.language, {
                    weekday: "long",
                    day: "numeric",
                    month: "long",
                  })}
                >
                  <span>
                    {formatDate(day.key, i18n.language, {
                      weekday: "short",
                    })}
                  </span>
                  <strong>{day.date.getDate()}</strong>
                </button>
              ))}

              <div className="schedule-time-axis" style={{ height: gridHeight }}>
                {hourMarks.map((minute) => (
                  <span
                    className="schedule-time-label"
                    key={minute}
                    style={{ top: `${((minute - rangeStart) / rangeMinutes) * 100}%` }}
                  >
                    {`${String(Math.floor(minute / 60)).padStart(2, "0")}:00`}
                  </span>
                ))}
              </div>

              {days.map((day) => {
                const lessons = dayLessons.get(day.key) ?? [];
                const current = day.key === todayKey
                  ? lessons.find((item) => item.start <= nowMinutes && item.end > nowMinutes)
                  : undefined;
                const next = day.key === todayKey && !current
                  ? lessons.find((item) => item.start > nowMinutes)
                  : undefined;
                const nowVisible =
                  day.key === todayKey && nowMinutes >= rangeStart && nowMinutes <= rangeEnd;

                return (
                  <div
                    className={`schedule-day-column${day.key === todayKey ? " is-today" : ""}`}
                    key={day.key}
                  >
                    <div className="schedule-day-body" style={{ height: gridHeight }}>
                      {hourMarks.map((minute) => (
                        <span
                          className="schedule-hour-line"
                          key={minute}
                          style={{ top: `${((minute - rangeStart) / rangeMinutes) * 100}%` }}
                        />
                      ))}
                      {lessons.length === 0 ? (
                        <span className="schedule-day-empty">{t("schedule.noDayLessons")}</span>
                      ) : null}
                      {lessons.map((item) => {
                        const subject = lessonSubject(item.lesson) || t("schedule.noSubject");
                        const isCurrent = current?.index === item.index;
                        const isNext = next?.index === item.index;
                        const top = ((item.start - rangeStart) / rangeMinutes) * 100;
                        const height = ((item.end - item.start) / rangeMinutes) * 100;
                        const teachers = item.lesson.groups
                          .flatMap((group) =>
                            group.teachers.map((teacher) => teacher.long_caption || teacher.caption),
                          )
                          .filter(Boolean);
                        const rooms = item.lesson.groups
                          .flatMap((group) => group.rooms.map((room) => room.long_caption || room.caption))
                          .filter(Boolean);

                        return (
                          <button
                            type="button"
                            className={`schedule-lesson${isCurrent ? " is-current" : ""}${isNext ? " is-next" : ""}`}
                            key={`${day.key}-${item.lesson.start}-${item.lesson.end}-${subject}-${item.index}`}
                            style={{
                              top: `${top}%`,
                              height: `${height}%`,
                              left: `calc(${(item.lane * 100) / item.laneCount}% + 2px)`,
                              width: `calc(${100 / item.laneCount}% - 4px)`,
                              "--subject-hue": stableHue(subject),
                            } as CSSProperties}
                            onClick={() => setSelectedLesson(item.lesson)}
                            title={`${subject} · ${formatTime(item.lesson.start)}–${formatTime(item.lesson.end)}`}
                          >
                            <strong>{subject}</strong>
                            <span className="schedule-lesson-time">
                              {formatTime(item.lesson.start)}–{formatTime(item.lesson.end)}
                            </span>
                            {height > 9 && rooms.length ? (
                              <span className="schedule-lesson-meta">{rooms.join(", ")}</span>
                            ) : null}
                            {height > 14 && teachers.length ? (
                              <span className="schedule-lesson-meta">{teachers.join(", ")}</span>
                            ) : null}
                            {isCurrent ? (
                              <span className="schedule-lesson-state">{t("schedule.current")}</span>
                            ) : isNext ? (
                              <span className="schedule-lesson-state">{t("schedule.nextLesson")}</span>
                            ) : null}
                          </button>
                        );
                      })}
                      {nowVisible ? (
                        <span
                          className="schedule-now-line"
                          style={{ top: `${((nowMinutes - rangeStart) / rangeMinutes) * 100}%` }}
                          aria-label={t("schedule.now")}
                        >
                          <span>{t("schedule.now")}</span>
                        </span>
                      ) : null}
                    </div>
                  </div>
                );
              })}
            </div>
          </div>

          {selectedLesson ? (
            <section className="schedule-details" aria-label={t("schedule.lessonDetails")}>
              <div className="schedule-details-heading">
                <div>
                  <p className="eyebrow">{t("schedule.lessonDetails")}</p>
                  <h2>{lessonSubject(selectedLesson) || t("schedule.noSubject")}</h2>
                </div>
                <button
                  type="button"
                  className="schedule-icon-button"
                  onClick={() => setSelectedLesson(null)}
                  aria-label={t("schedule.closeDetails")}
                >
                  <X size={17} aria-hidden="true" />
                </button>
              </div>
              <div className="schedule-details-grid">
                <div>
                  <Clock3 size={16} aria-hidden="true" />
                  <span>
                    {formatDate(selectedLesson.date, i18n.language, {
                      weekday: "long",
                      day: "numeric",
                      month: "long",
                    })}
                    {" · "}
                    {formatTime(selectedLesson.start)}–{formatTime(selectedLesson.end)}
                  </span>
                </div>
                <div>
                  <MapPin size={16} aria-hidden="true" />
                  <span>
                    {selectedLesson.groups
                      .flatMap((group) =>
                        group.rooms.map((room) => room.long_caption || room.caption),
                      )
                      .filter(Boolean)
                      .join(", ") || t("schedule.notListed")}
                  </span>
                </div>
                <div>
                  <Users size={16} aria-hidden="true" />
                  <span>
                    {selectedLesson.groups
                      .flatMap((group) =>
                        group.teachers.map((teacher) => teacher.long_caption || teacher.caption),
                      )
                      .filter(Boolean)
                      .join(", ") || t("schedule.notListed")}
                  </span>
                </div>
              </div>
            </section>
          ) : null}
        </>
      ) : null}
    </section>
  );
}
