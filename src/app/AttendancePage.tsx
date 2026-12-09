import { useCallback, useEffect, useMemo, useState } from "react";
import type { CSSProperties } from "react";
import {
  CalendarDays,
  Copy,
  LoaderCircle,
  RefreshCw,
  Search,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  getNativeAttendance,
  isDesktopApp,
} from "../lib/tauri";
import {
  attendanceSeenStorageKey,
  defaultAttendanceWarningSettings,
  loadAttendanceWarningSettings,
  saveAttendanceWarningSettings,
} from "../lib/attendanceStorage";
import type { AttendanceWarningSettings } from "../lib/attendanceStorage";
import { countAbsencesByCourse } from "../lib/attendanceWarnings";
import type {
  AttendanceRangeName,
  AttendanceRangeRequest,
  WilmaAttendanceMark,
  WilmaAttendanceMarkType,
  WilmaAttendanceReport,
} from "../lib/tauri";

type AttendanceRangeChoice = AttendanceRangeName;
type AttendanceErrorCause =
  | "http"
  | "accessDenied"
  | "network"
  | "session"
  | "accountIdentifier"
  | "range"
  | "unexpected"
  | "parser"
  | "unknown";

interface AttendanceWeek {
  key: string;
  dates: string[];
}

function diagnosticErrorText(error: unknown, depth = 0): string {
  if (depth > 2) return "";
  if (typeof error === "string") {
    const trimmed = error.trim();
    if (trimmed.startsWith("{")) {
      try {
        return diagnosticErrorText(JSON.parse(trimmed), depth + 1);
      } catch {
        return trimmed;
      }
    }
    return trimmed;
  }
  if (error instanceof Error) return `${error.name} ${error.message}`;
  if (typeof error !== "object" || error === null) return "";

  const record = error as Record<string, unknown>;
  return ["message", "error", "reason", "cause", "data", "details"]
    .map((key) => diagnosticErrorText(record[key], depth + 1))
    .filter(Boolean)
    .join(" ");
}

function attendanceErrorCause(error: unknown): AttendanceErrorCause {
  const message = diagnosticErrorText(error).toLowerCase();
  if (message.includes("http status")) return "http";
  if (message.includes("denied access")) return "accessDenied";
  if (
    message.includes("session") ||
    message.includes("not logged in") ||
    message.includes("not authenticated")
  ) {
    return "session";
  }
  if (
    message.includes("connection") ||
    message.includes("request failed") ||
    message.includes("transport") ||
    message.includes("response could not be read")
  ) {
    return "network";
  }
  if (message.includes("account identifier") || message.includes("user identifier")) {
    return "accountIdentifier";
  }
  if (message.includes("attendance range") || message.includes("attendance date range")) {
    return "range";
  }
  if (message.includes("unexpected response") || message.includes("redirect")) {
    return "unexpected";
  }
  if (message.includes("html parser")) return "parser";
  return "unknown";
}

function diagnosticHttpStatus(error: unknown): string | null {
  return diagnosticErrorText(error).match(/http status\s+(\d{3})/i)?.[1] ?? null;
}

function localDateKey(date: Date): string {
  return [
    date.getFullYear(),
    String(date.getMonth() + 1).padStart(2, "0"),
    String(date.getDate()).padStart(2, "0"),
  ].join("-");
}

function dateFromKey(key: string): Date {
  const [year, month, day] = key.split("-").map(Number);
  return new Date(year, month - 1, day, 12);
}

function addDays(date: Date, count: number): Date {
  const result = new Date(date);
  result.setDate(result.getDate() + count);
  return result;
}

function mondayOf(date: Date): Date {
  return addDays(date, -((date.getDay() + 6) % 7));
}

function safeMarkColor(color: string | null): string {
  return color && /^#(?:[\da-f]{3}|[\da-f]{4}|[\da-f]{6}|[\da-f]{8})$/i.test(color)
    ? color
    : "var(--accent)";
}

function markStyle(color: string | null): CSSProperties {
  return { "--mark-color": safeMarkColor(color) } as CSSProperties;
}

function collectTypes(report: WilmaAttendanceReport): WilmaAttendanceMarkType[] {
  const types = new Map<number, WilmaAttendanceMarkType>();
  for (const type of report.types) types.set(type.id, type);
  for (const mark of report.marks) {
    if (!types.has(mark.mark_type.id)) types.set(mark.mark_type.id, mark.mark_type);
  }
  return [...types.values()].sort((a, b) => a.code.localeCompare(b.code));
}

function makeWeeks(marks: WilmaAttendanceMark[]): AttendanceWeek[] {
  const weeks = new Set<string>();
  for (const mark of marks) {
    const date = dateFromKey(mark.date);
    if (Number.isNaN(date.getTime())) continue;
    weeks.add(localDateKey(mondayOf(date)));
  }

  return [...weeks]
    .sort((a, b) => a.localeCompare(b))
    .map((start) => ({
      key: start,
      dates: Array.from({ length: 7 }, (_, index) =>
        localDateKey(addDays(dateFromKey(start), index)),
      ),
    }));
}

function normalized(value: string): string {
  return value.trim().toLocaleLowerCase();
}

function markSearchText(mark: WilmaAttendanceMark): string {
  return [
    mark.mark_type.code,
    mark.mark_type.description,
    mark.title,
    mark.name,
    mark.course,
    mark.comment,
    mark.teacher,
    mark.teacher_code,
    mark.clarification,
  ]
    .filter(Boolean)
    .join(" ");
}

function schoolYearStart(): string {
  const today = new Date();
  const year = today.getMonth() >= 7 ? today.getFullYear() : today.getFullYear() - 1;
  return `${year}-08-01`;
}

export function AttendancePage({ accountId }: { accountId: string | null }) {
  const { t, i18n } = useTranslation();
  const [report, setReport] = useState<WilmaAttendanceReport | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [reloadKey, setReloadKey] = useState(0);
  const [rangeChoice, setRangeChoice] = useState<AttendanceRangeChoice>("schoolYear");
  const [period, setPeriod] = useState(1);
  const [customStart, setCustomStart] = useState(schoolYearStart);
  const [customEnd, setCustomEnd] = useState(() => localDateKey(new Date()));
  const [request, setRequest] = useState<AttendanceRangeRequest>({
    range: "schoolYear",
  });
  const [newMarkKeys, setNewMarkKeys] = useState<Set<string>>(new Set());
  const [trackingUnavailable, setTrackingUnavailable] = useState(false);
  const [search, setSearch] = useState("");
  const [typeFilter, setTypeFilter] = useState("all");
  const [courseFilter, setCourseFilter] = useState("all");
  const [newOnly, setNewOnly] = useState(false);
  const [selectedDate, setSelectedDate] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [copyFailed, setCopyFailed] = useState(false);
  const [warningSettings, setWarningSettings] = useState<AttendanceWarningSettings>({
    ...defaultAttendanceWarningSettings,
  });
  const [warningSettingsAccountId, setWarningSettingsAccountId] = useState<string | null>(null);
  const [warningSettingsError, setWarningSettingsError] = useState(false);
  const [warningLimitInputError, setWarningLimitInputError] = useState(false);
  const [warningLimitDrafts, setWarningLimitDrafts] = useState<Record<string, string>>({});
  const [warningBufferDraft, setWarningBufferDraft] = useState(
    String(defaultAttendanceWarningSettings.warningBuffer),
  );
  const warningSettingsReady =
    accountId !== null && warningSettingsAccountId === accountId;

  useEffect(() => {
    setNewMarkKeys(new Set());
    setTrackingUnavailable(false);
  }, [accountId]);

  useEffect(() => {
    setWarningSettings({ ...defaultAttendanceWarningSettings });
    setWarningSettingsAccountId(null);
    setWarningSettingsError(false);
    setWarningLimitInputError(false);
    setWarningLimitDrafts({});
    setWarningBufferDraft(String(defaultAttendanceWarningSettings.warningBuffer));
    if (!accountId) return;

    try {
      const loaded = loadAttendanceWarningSettings(window.localStorage, accountId);
      setWarningSettings(loaded);
      setWarningLimitDrafts(
        Object.fromEntries(
          Object.entries(loaded.courseLimits).map(([course, limit]) => [
            course,
            String(limit),
          ]),
        ),
      );
      setWarningBufferDraft(String(loaded.warningBuffer));
      setWarningSettingsAccountId(accountId);
    } catch (reason) {
      console.error("Could not load local attendance warning settings.", reason);
      setWarningSettingsError(true);
    }
  }, [accountId]);

  useEffect(() => {
    if (!accountId || !isDesktopApp()) return;
    let active = true;
    setLoading(true);
    setError(null);
    setReport(null);
    setSelectedDate(null);

    void getNativeAttendance(accountId, request)
      .then((result) => {
        if (!active) return;
        setReport(result);

        try {
          const storageKey = attendanceSeenStorageKey(accountId);
          const previousValue = window.localStorage.getItem(storageKey);
          const previousValueParsed: unknown = previousValue ? JSON.parse(previousValue) : [];
          const previousKeys = Array.isArray(previousValueParsed)
            ? previousValueParsed.filter((key): key is string => typeof key === "string")
            : [];
          const previous = new Set(previousKeys);
          const currentKeys = result.marks.map((mark) => mark.key);
          const newlyDetected =
            previousValue === null
              ? []
              : currentKeys.filter((key) => !previous.has(key));
          setNewMarkKeys((current) => new Set([...current, ...newlyDetected]));
          const merged = [...new Set([...previous, ...currentKeys])].slice(-10000);
          window.localStorage.setItem(storageKey, JSON.stringify(merged));
          setTrackingUnavailable(false);
        } catch {
          setNewMarkKeys(new Set());
          setTrackingUnavailable(true);
        }
      })
      .catch((reason: unknown) => {
        if (active) setError(reason);
      })
      .finally(() => {
        if (active) setLoading(false);
      });

    return () => {
      active = false;
    };
  }, [accountId, request, reloadKey]);

  const types = useMemo(() => (report ? collectTypes(report) : []), [report]);
  const courses = useMemo(
    () =>
      [...new Set((report?.marks ?? []).map((mark) => mark.course).filter((course): course is string => Boolean(course)))]
        .sort((a, b) => a.localeCompare(b)),
    [report],
  );
  const typeCounts = useMemo(() => {
    const counts = new Map<number, number>();
    for (const mark of report?.marks ?? []) {
      counts.set(mark.mark_type.id, (counts.get(mark.mark_type.id) ?? 0) + 1);
    }
    return counts;
  }, [report]);

  const filteredMarks = useMemo(() => {
    const query = normalized(search);
    return (report?.marks ?? [])
      .filter((mark) => typeFilter === "all" || String(mark.mark_type.id) === typeFilter)
      .filter((mark) => courseFilter === "all" || mark.course === courseFilter)
      .filter((mark) => !newOnly || newMarkKeys.has(mark.key))
      .filter((mark) => !selectedDate || mark.date === selectedDate)
      .filter((mark) => !query || normalized(markSearchText(mark)).includes(query))
      .slice()
      .sort((a, b) => b.date.localeCompare(a.date) || (a.hour ?? 0) - (b.hour ?? 0));
  }, [courseFilter, newMarkKeys, newOnly, report, search, selectedDate, typeFilter]);

  const weeks = useMemo(() => makeWeeks(filteredMarks), [filteredMarks]);
  const courseRows = useMemo(() => {
    const byCourse = new Map<string, Map<number, number>>();
    for (const mark of report?.marks ?? []) {
      const course = mark.course?.trim() || t("attendance.noCourse");
      const counts = byCourse.get(course) ?? new Map<number, number>();
      counts.set(mark.mark_type.id, (counts.get(mark.mark_type.id) ?? 0) + 1);
      byCourse.set(course, counts);
    }
    return [...byCourse.entries()]
      .map(([course, counts]) => ({
        course,
        counts,
        total: [...counts.values()].reduce((sum, count) => sum + count, 0),
      }))
      .sort((a, b) => a.course.localeCompare(b.course));
  }, [report, t]);

  const absenceCounts = useMemo(
    () =>
      countAbsencesByCourse(
        report?.marks ?? [],
        warningSettings.absenceTypeIds,
        t("attendance.noCourse"),
      ),
    [report, t, warningSettings.absenceTypeIds],
  );

  const absenceWarnings = useMemo(() => {
    if (!warningSettingsReady) return [];
    return courseRows.flatMap((row) => {
      const limit = warningSettings.courseLimits[row.course];
      if (!limit || row.course === t("attendance.noCourse")) return [];
      const count = absenceCounts.get(row.course) ?? 0;
      const warningThreshold = Math.max(1, limit - warningSettings.warningBuffer);
      if (count < warningThreshold) return [];
      return [{
        course: row.course,
        count,
        limit,
        status: count > limit ? "exceeded" : count === limit ? "reached" : "approaching",
      }];
    });
  }, [absenceCounts, courseRows, t, warningSettings, warningSettingsReady]);

  const formatDate = useCallback(
    (value: string, options: Intl.DateTimeFormatOptions) =>
      new Intl.DateTimeFormat(i18n.language, options).format(dateFromKey(value)),
    [i18n.language],
  );

  const persistWarningSettings = (next: AttendanceWarningSettings) => {
    if (!accountId || !warningSettingsReady) return false;
    try {
      saveAttendanceWarningSettings(window.localStorage, accountId, next);
      setWarningSettings(next);
      setWarningSettingsError(false);
      return true;
    } catch (reason) {
      console.error("Could not save local attendance warning settings.", reason);
      setWarningSettingsError(true);
      return false;
    }
  };

  const toggleAbsenceType = (typeId: number, checked: boolean) => {
    const absenceTypeIds = new Set(warningSettings.absenceTypeIds);
    if (checked) absenceTypeIds.add(typeId);
    else absenceTypeIds.delete(typeId);
    persistWarningSettings({
      ...warningSettings,
      absenceTypeIds: [...absenceTypeIds],
    });
  };

  const commitWarningBuffer = () => {
    const value = Number(warningBufferDraft);
    if (!/^\d+$/.test(warningBufferDraft) || !Number.isSafeInteger(value)) {
      setWarningLimitInputError(true);
      setWarningBufferDraft(String(warningSettings.warningBuffer));
      return;
    }
    setWarningLimitInputError(false);
    persistWarningSettings({ ...warningSettings, warningBuffer: value });
  };

  const commitCourseLimit = (course: string) => {
    const draft = warningLimitDrafts[course] ?? "";
    if (!draft.trim()) {
      const courseLimits = { ...warningSettings.courseLimits };
      delete courseLimits[course];
      if (persistWarningSettings({ ...warningSettings, courseLimits })) {
        setWarningLimitDrafts((current) => ({ ...current, [course]: "" }));
      }
      return;
    }

    const value = Number(draft);
    if (!/^\d+$/.test(draft) || !Number.isSafeInteger(value) || value <= 0) {
      setWarningLimitInputError(true);
      setWarningLimitDrafts((current) => ({
        ...current,
        [course]: String(warningSettings.courseLimits[course] ?? ""),
      }));
      return;
    }

    setWarningLimitInputError(false);
    const courseLimits = { ...warningSettings.courseLimits, [course]: value };
    if (persistWarningSettings({ ...warningSettings, courseLimits })) {
      setWarningLimitDrafts((current) => ({ ...current, [course]: String(value) }));
    }
  };

  const chooseRange = (value: AttendanceRangeChoice) => {
    setRangeChoice(value);
    setSelectedDate(null);
    if (value !== "custom") {
      setRequest(value === "period" ? { range: "period", period } : { range: value });
    }
  };

  const applyCustomRange = () => {
    if (!customStart || !customEnd || customStart > customEnd) return;
    setSelectedDate(null);
    setRequest({ range: "custom", startDate: customStart, endDate: customEnd });
  };

  const copyDiagnostics = async () => {
    const rangeDescription =
      request.range === "period" ? `${request.range} ${request.period ?? ""}`.trim() : request.range;
    const httpStatus = diagnosticHttpStatus(error);
    const diagnostics = [
      "Wilma Desktop attendance diagnostics",
      `Operation: ${t("attendance.loadError")}`,
      `Cause: ${attendanceErrorCause(error)}`,
      ...(httpStatus ? [`HTTP status: ${httpStatus}`] : []),
      `Range: ${rangeDescription}`,
      "Account identifiers and attendance details are not included.",
    ].join("\n");
    try {
      await navigator.clipboard.writeText(diagnostics);
      setCopied(true);
      setCopyFailed(false);
    } catch {
      setCopied(false);
      setCopyFailed(true);
    }
  };

  if (!accountId || !isDesktopApp()) {
    return <p className="browser-preview-note">{t("attendance.desktopRequired")}</p>;
  }

  const weekdays = Array.from({ length: 7 }, (_, index) =>
    new Intl.DateTimeFormat(i18n.language, { weekday: "short" }).format(
      addDays(dateFromKey("2024-01-01"), index),
    ),
  );

  return (
    <section className="attendance-page" aria-label={t("nav.attendance")}>
      <div className="attendance-toolbar">
        <div className="attendance-range-controls">
          <label className="attendance-field">
            <span>{t("attendance.range")}</span>
            <select
              value={rangeChoice}
              onChange={(event) => chooseRange(event.target.value as AttendanceRangeChoice)}
            >
              <option value="fourWeeks">{t("attendance.fourWeeks")}</option>
              <option value="autumn">{t("attendance.autumn")}</option>
              <option value="spring">{t("attendance.spring")}</option>
              <option value="period">{t("attendance.period")}</option>
              <option value="schoolYear">{t("attendance.schoolYear")}</option>
              <option value="custom">{t("attendance.customRange")}</option>
            </select>
          </label>
          {rangeChoice === "period" ? (
            <label className="attendance-field attendance-period-select">
              <span>{t("attendance.periodNumber")}</span>
              <select
                value={period}
                onChange={(event) => {
                  const value = Number(event.target.value);
                  setPeriod(value);
                  setRequest({ range: "period", period: value });
                }}
              >
                {Array.from({ length: 5 }, (_, index) => index + 1).map((value) => (
                  <option value={value} key={value}>{t("attendance.periodNumberValue", { count: value })}</option>
                ))}
              </select>
            </label>
          ) : null}
          {rangeChoice === "custom" ? (
            <div className="attendance-custom-range">
              <label className="attendance-field">
                <span>{t("attendance.startDate")}</span>
                <input type="date" value={customStart} onChange={(event) => setCustomStart(event.target.value)} />
              </label>
              <label className="attendance-field">
                <span>{t("attendance.endDate")}</span>
                <input type="date" value={customEnd} onChange={(event) => setCustomEnd(event.target.value)} />
              </label>
              <button
                type="button"
                className="secondary-button"
                onClick={applyCustomRange}
                disabled={!customStart || !customEnd || customStart > customEnd}
              >
                <CalendarDays size={15} aria-hidden="true" />
                {t("attendance.applyRange")}
              </button>
            </div>
          ) : null}
        </div>
        <button
          type="button"
          className="attendance-refresh secondary-button"
          onClick={() => setReloadKey((value) => value + 1)}
          disabled={loading}
          aria-label={t("attendance.refresh")}
        >
          <RefreshCw size={15} aria-hidden="true" />
          {t("attendance.refresh")}
        </button>
      </div>

      {trackingUnavailable ? (
        <p className="attendance-note" role="status">{t("attendance.newMarksUnavailable")}</p>
      ) : null}

      {error !== null ? (
        <section className="attendance-error" role="alert">
          <p>{t("attendance.loadError")}</p>
          <p>{t(`attendance.errorCauses.${attendanceErrorCause(error)}`)}</p>
          <div>
            <button type="button" className="secondary-button" onClick={() => setReloadKey((value) => value + 1)}>
              <RefreshCw size={15} aria-hidden="true" />
              {t("attendance.retry")}
            </button>
            <button type="button" className="secondary-button" onClick={() => void copyDiagnostics()}>
              <Copy size={15} aria-hidden="true" />
              {t("attendance.copyDiagnostics")}
            </button>
            {copied ? <span role="status">{t("attendance.diagnosticsCopied")}</span> : null}
            {copyFailed ? <span role="status">{t("attendance.diagnosticsCopyFailed")}</span> : null}
          </div>
        </section>
      ) : null}

      {loading ? (
        <div className="attendance-loading" role="status" aria-busy="true">
          <LoaderCircle size={18} className="is-spinning" aria-hidden="true" />
          {t("attendance.loading")}
          <div className="attendance-skeleton-grid">
            {Array.from({ length: 7 }, (_, index) => <div className="skeleton" key={index} />)}
          </div>
        </div>
      ) : null}

      {!loading && !error && report ? (
        <>
          <section className="attendance-summary" aria-label={t("attendance.summary")}>
            {types.length ? types.map((type) => (
              <article className="attendance-summary-card" key={type.id} style={markStyle(type.color)}>
                <span className="attendance-type-code">{type.code || "—"}</span>
                <strong>{typeCounts.get(type.id) ?? 0}</strong>
                <span>{type.description || t("attendance.unknownMark")}</span>
              </article>
            )) : (
              <div className="attendance-empty-card">{t("attendance.noMarks")}</div>
            )}
          </section>

          <section className="attendance-card absence-warning-card">
            <div className="attendance-section-heading">
              <div>
                <p className="eyebrow">{t("attendance.warningsEyebrow")}</p>
                <h2>{t("attendance.warningsTitle")}</h2>
              </div>
            </div>
            <p className="absence-warning-description">
              {t("attendance.warningsDescription")}
            </p>
            <div className="absence-warning-type-setting">
              <h3>{t("attendance.absenceTypes")}</h3>
              {types.length ? (
                <div className="absence-warning-type-list">
                  {types.map((type) => (
                    <label className="absence-warning-type-option" key={type.id}>
                      <input
                        type="checkbox"
                        checked={warningSettings.absenceTypeIds.includes(type.id)}
                        disabled={!warningSettingsReady}
                        onChange={(event) => toggleAbsenceType(type.id, event.target.checked)}
                      />
                      <span className="attendance-type-code">{type.code || "—"}</span>
                      <span>{type.description || t("attendance.unknownMark")}</span>
                    </label>
                  ))}
                </div>
              ) : (
                <p className="attendance-empty-text">{t("attendance.warningNoTypes")}</p>
              )}
            </div>
            <label className="absence-warning-buffer">
              <span>{t("attendance.warningBuffer")}</span>
              <input
                type="number"
                min="0"
                step="1"
                value={warningBufferDraft}
                disabled={!warningSettingsReady}
                onChange={(event) => setWarningBufferDraft(event.target.value)}
                onBlur={commitWarningBuffer}
              />
            </label>
            <p className="absence-warning-help">{t("attendance.warningBufferHelp")}</p>
            {warningSettings.absenceTypeIds.length === 0 ? (
              <p className="attendance-note">{t("attendance.warningSelectTypes")}</p>
            ) : null}
            {warningSettingsError ? (
              <p className="attendance-error-message" role="alert">
                {t("attendance.warningSettingsError")}
              </p>
            ) : null}
            {warningLimitInputError ? (
              <p className="attendance-error-message" role="alert">
                {t("attendance.warningInputError")}
              </p>
            ) : null}
            {absenceWarnings.length ? (
              <div className="absence-warning-list" aria-live="polite">
                {absenceWarnings.map((warning) => (
                  <article
                    className={`absence-warning-item is-${warning.status}`}
                    key={warning.course}
                  >
                    {t(`attendance.${warning.status}Limit`, {
                      course: warning.course,
                      count: warning.count,
                      limit: warning.limit,
                    })}
                  </article>
                ))}
              </div>
            ) : null}
          </section>

          <section className="attendance-card">
            <div className="attendance-section-heading">
              <div>
                <p className="eyebrow">{t("attendance.timelineEyebrow")}</p>
                <h2>{t("attendance.timelineTitle")}</h2>
              </div>
              {selectedDate ? (
                <button type="button" className="attendance-clear-date" onClick={() => setSelectedDate(null)}>
                  {t("attendance.clearDateFilter")}
                </button>
              ) : null}
            </div>
            {weeks.length ? (
              <div className="attendance-calendar-scroll">
                <div className="attendance-calendar">
                  <div className="attendance-week-label" aria-hidden="true" />
                  {weekdays.map((day, index) => (
                    <div className="attendance-weekday" key={`${index}-${day}`}>{day}</div>
                  ))}
                  {weeks.map((week) => (
                    <div className="attendance-week-row" key={week.key}>
                      <div className="attendance-week-label">
                        {formatDate(week.key, { day: "numeric", month: "short" })}
                      </div>
                      {week.dates.map((date) => {
                        const dayMarks = filteredMarks.filter((mark) => mark.date === date);
                        return (
                          <button
                            type="button"
                            className={`attendance-day-cell${selectedDate === date ? " is-selected" : ""}${dayMarks.length ? " has-marks" : ""}`}
                            key={date}
                            onClick={() => setSelectedDate(selectedDate === date ? null : date)}
                            aria-label={`${formatDate(date, { weekday: "long", day: "numeric", month: "long" })}, ${t("attendance.markCount", { count: dayMarks.length })}`}
                          >
                            <span className="attendance-day-number">{dateFromKey(date).getDate()}</span>
                            {dayMarks.map((mark) => (
                              <span
                                className={`attendance-mark-chip${newMarkKeys.has(mark.key) ? " is-new" : ""}`}
                                key={mark.key}
                                style={markStyle(mark.mark_type.color)}
                                title={`${mark.mark_type.description}${mark.course ? ` · ${mark.course}` : ""}`}
                              >
                                {mark.hour !== null ? <span>{mark.hour}.</span> : null}
                                <strong>{mark.mark_type.code}</strong>
                              </span>
                            ))}
                          </button>
                        );
                      })}
                    </div>
                  ))}
                </div>
              </div>
            ) : (
              <p className="attendance-empty-text">{t("attendance.noMarks")}</p>
            )}
          </section>

          {types.length ? (
            <section className="attendance-card">
              <div className="attendance-section-heading">
                <div>
                  <p className="eyebrow">{t("attendance.legendEyebrow")}</p>
                  <h2>{t("attendance.legendTitle")}</h2>
                </div>
              </div>
              <div className="attendance-legend">
                {types.map((type) => (
                  <div className="attendance-legend-item" key={type.id} style={markStyle(type.color)}>
                    <span className="attendance-legend-swatch" />
                    <strong>{type.code}</strong>
                    <span>{type.description}</span>
                  </div>
                ))}
              </div>
            </section>
          ) : null}

          <section className="attendance-card">
            <div className="attendance-section-heading">
              <div>
                <p className="eyebrow">{t("attendance.coursesEyebrow")}</p>
                <h2>{t("attendance.coursesTitle")}</h2>
              </div>
            </div>
            {courseRows.length ? (
              <div className="attendance-table-scroll">
                <table className="attendance-course-table">
                  <thead>
                    <tr>
                      <th scope="col">{t("attendance.course")}</th>
                      <th scope="col">{t("attendance.totalMarks")}</th>
                      <th scope="col">{t("attendance.countedAbsences")}</th>
                      <th scope="col">{t("attendance.courseLimit")}</th>
                      {types.map((type) => (
                        <th scope="col" key={type.id} title={type.description}>
                          <span className="attendance-table-type" style={markStyle(type.color)}>{type.code}</span>
                        </th>
                      ))}
                    </tr>
                  </thead>
                  <tbody>
                    {courseRows.map((row) => (
                      <tr key={row.course}>
                        <th scope="row">{row.course}</th>
                        <td>{row.total}</td>
                        <td>{absenceCounts.get(row.course) ?? 0}</td>
                        <td>
                          {row.course !== t("attendance.noCourse") ? (
                            <input
                              className="attendance-course-limit"
                              type="number"
                              min="1"
                              step="1"
                              aria-label={t("attendance.courseLimitFor", { course: row.course })}
                              placeholder={t("attendance.noLimit")}
                              value={
                                warningLimitDrafts[row.course] ??
                                String(warningSettings.courseLimits[row.course] ?? "")
                              }
                              disabled={!warningSettingsReady}
                              onChange={(event) => {
                                setWarningLimitDrafts((current) => ({
                                  ...current,
                                  [row.course]: event.target.value,
                                }));
                              }}
                              onBlur={() => commitCourseLimit(row.course)}
                            />
                          ) : (
                            <span className="attendance-cell-percent">—</span>
                          )}
                        </td>
                        {types.map((type) => {
                          const count = row.counts.get(type.id) ?? 0;
                          const percentage = row.total ? Math.round((count / row.total) * 100) : 0;
                          return (
                            <td key={type.id} title={t("attendance.courseMarkPercent", { percent: percentage })}>
                              <strong>{count}</strong>
                              <span className="attendance-cell-percent">{percentage}%</span>
                            </td>
                          );
                        })}
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            ) : (
              <p className="attendance-empty-text">{t("attendance.noCourseMarks")}</p>
            )}
          </section>

          <section className="attendance-card">
            <div className="attendance-section-heading">
              <div>
                <p className="eyebrow">{t("attendance.detailsEyebrow")}</p>
                <h2>{t("attendance.detailsTitle")}</h2>
              </div>
              <span className="attendance-result-count">{t("attendance.markCount", { count: filteredMarks.length })}</span>
            </div>
            <div className="attendance-filters">
              <label className="attendance-search">
                <Search size={16} aria-hidden="true" />
                <span className="visually-hidden">{t("attendance.search")}</span>
                <input
                  type="search"
                  value={search}
                  onChange={(event) => setSearch(event.target.value)}
                  placeholder={t("attendance.search")}
                />
              </label>
              <label className="attendance-filter-field">
                <span>{t("attendance.markType")}</span>
                <select value={typeFilter} onChange={(event) => setTypeFilter(event.target.value)}>
                  <option value="all">{t("attendance.allTypes")}</option>
                  {types.map((type) => <option value={type.id} key={type.id}>{type.code} · {type.description}</option>)}
                </select>
              </label>
              <label className="attendance-filter-field">
                <span>{t("attendance.course")}</span>
                <select value={courseFilter} onChange={(event) => setCourseFilter(event.target.value)}>
                  <option value="all">{t("attendance.allCourses")}</option>
                  {courses.map((course) => <option value={course} key={course}>{course}</option>)}
                </select>
              </label>
              <button
                type="button"
                className={`attendance-new-filter${newOnly ? " is-active" : ""}`}
                aria-pressed={newOnly}
                onClick={() => setNewOnly((value) => !value)}
              >
                {t("attendance.newOnly")}
              </button>
            </div>
            {selectedDate ? (
              <p className="attendance-date-filter-note">
                {t("attendance.dateFilter", { date: formatDate(selectedDate, { weekday: "long", day: "numeric", month: "long" }) })}
              </p>
            ) : null}
            {filteredMarks.length ? (
              <div className="attendance-detail-list">
                {filteredMarks.map((mark) => (
                  <article className="attendance-detail-row" key={mark.key} style={markStyle(mark.mark_type.color)}>
                    <span className="attendance-detail-marker" />
                    <time dateTime={mark.date}>{formatDate(mark.date, { day: "numeric", month: "short", year: "numeric" })}</time>
                    <span className="attendance-detail-hour">
                      {mark.hour !== null ? t("attendance.lessonNumber", { number: mark.hour }) : t("attendance.noLessonNumber")}
                    </span>
                    <div className="attendance-detail-main">
                      <div className="attendance-detail-title">
                        <strong>{mark.mark_type.code || t("attendance.unknownMark")}</strong>
                        <span>{mark.mark_type.description || mark.title}</span>
                        {newMarkKeys.has(mark.key) ? <span className="attendance-new-badge">{t("attendance.new")}</span> : null}
                      </div>
                      <p>
                        {[mark.course, mark.name, mark.teacher].filter(Boolean).join(" · ") || mark.title}
                      </p>
                      {mark.comment || mark.clarification ? (
                        <p className="attendance-detail-note">{[mark.comment, mark.clarification].filter(Boolean).join(" · ")}</p>
                      ) : null}
                    </div>
                  </article>
                ))}
              </div>
            ) : (
              <p className="attendance-empty-text">{t("attendance.noFilteredMarks")}</p>
            )}
          </section>
        </>
      ) : null}
    </section>
  );
}
