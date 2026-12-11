import { useEffect, useMemo, useState } from "react";
import type { ReactNode } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useLocation, useNavigate } from "react-router-dom";
import {
  ArrowLeft,
  BookOpen,
  CalendarDays,
  ClipboardCheck,
  Copy,
  GraduationCap,
  LoaderCircle,
  Megaphone,
  RefreshCw,
  Users,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  getNativeBulletin,
  getNativeBulletins,
  getNativeOverview,
  isDesktopApp,
} from "../lib/tauri";
import type {
  WilmaBulletin,
  WilmaCourse,
  WilmaExam,
  WilmaHomework,
  WilmaOverview,
} from "../lib/tauri";

export type SchoolDataKind =
  | "homework"
  | "exams"
  | "grades"
  | "announcements"
  | "courses";

type DateFilter = "all" | "upcoming" | "past";
type DiagnosticCause =
  | "http"
  | "network"
  | "accessDenied"
  | "session"
  | "accountIdentifier"
  | "invalidUser"
  | "unexpected"
  | "parser"
  | "unsupportedBulletin"
  | "unknown";

interface SchoolDataRouteState {
  searchAnnouncementId?: number;
  searchHomework?: {
    date: string;
    row: number;
    groupId: number | null;
  };
}

const pageIcons = {
  homework: BookOpen,
  exams: ClipboardCheck,
  grades: GraduationCap,
  announcements: Megaphone,
  courses: Users,
} satisfies Record<SchoolDataKind, typeof BookOpen>;

function localDateKey(date: Date): string {
  return [
    date.getFullYear(),
    String(date.getMonth() + 1).padStart(2, "0"),
    String(date.getDate()).padStart(2, "0"),
  ].join("-");
}

function formatDate(value: string | null, language: string): string {
  if (!value) return "—";
  const date = new Date(`${value}T12:00:00`);
  if (Number.isNaN(date.getTime())) return value;
  return new Intl.DateTimeFormat(language, {
    day: "numeric",
    month: "short",
    year: "numeric",
  }).format(date);
}

function dateStatus(value: string): "upcoming" | "past" {
  return value >= localDateKey(new Date()) ? "upcoming" : "past";
}

function sortByDate<T extends { date: string }>(items: T[]): T[] {
  const today = localDateKey(new Date());
  return [...items].sort((a, b) => {
    const aUpcoming = a.date >= today;
    const bUpcoming = b.date >= today;
    if (aUpcoming !== bUpcoming) return aUpcoming ? -1 : 1;
    return aUpcoming
      ? a.date.localeCompare(b.date)
      : b.date.localeCompare(a.date);
  });
}

function homeworkDomId(item: WilmaHomework): string {
  return `homework-result-${item.group_id ?? "none"}-${item.row}-${item.date}`;
}

function isGraded(exam: WilmaExam): boolean {
  return Boolean(exam.grade || exam.verbal_grade);
}

function bulletinsBySection(bulletins: WilmaBulletin[]) {
  const sections: { section: WilmaBulletin["section"]; items: WilmaBulletin[] }[] = [];
  for (const section of ["current", "permanent", "old", null] as const) {
    const items = bulletins.filter((bulletin) => bulletin.section === section);
    if (items.length) sections.push({ section, items });
  }
  return sections;
}

function safeTarget(href: string | undefined, schoolUrl: string | null): string | null {
  if (!href || !schoolUrl) return null;
  try {
    const url = new URL(href, schoolUrl);
    if (url.protocol === "https:" || url.protocol === "http:" || url.protocol === "mailto:") {
      return url.href;
    }
  } catch {
    return null;
  }
  return null;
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

function diagnosticCause(error: unknown): DiagnosticCause {
  const message = diagnosticErrorText(error).toLowerCase();
  if (message.includes("http status")) return "http";
  if (
    message.includes("connection") ||
    message.includes("request failed") ||
    message.includes("transport") ||
    message.includes("response could not be read")
  ) {
    return "network";
  }
  if (message.includes("denied access")) return "accessDenied";
  if (
    message.includes("session") ||
    message.includes("not logged in") ||
    message.includes("not authenticated") ||
    message.includes("credentials missing")
  ) {
    return "session";
  }
  if (message.includes("account identifier")) return "accountIdentifier";
  if (message.includes("invalid user identifier")) return "invalidUser";
  if (message.includes("unsupported structure")) return "unsupportedBulletin";
  if (message.includes("unexpected response")) return "unexpected";
  if (message.includes("html parser")) return "parser";
  return "unknown";
}

function diagnosticCauseLabel(cause: DiagnosticCause): string {
  const labels: Record<DiagnosticCause, string> = {
    http: "Wilma returned an HTTP error",
    network: "network request failed",
    accessDenied: "Wilma denied access",
    session: "Wilma session is unavailable",
    accountIdentifier: "Wilma account identifier is unavailable",
    invalidUser: "selected Wilma role has an invalid identifier",
    unexpected: "Wilma returned an unexpected response",
    parser: "Wilma page parser failed",
    unsupportedBulletin: "Wilma announcement structure is unsupported",
    unknown: "unrecognized native error format",
  };
  return labels[cause];
}

export function SchoolDataPage({
  accountId,
  kind,
  schoolUrl,
}: {
  accountId: string | null;
  kind: SchoolDataKind;
  schoolUrl: string | null;
}) {
  const { t, i18n } = useTranslation();
  const location = useLocation();
  const navigate = useNavigate();
  const routeState = location.state as SchoolDataRouteState | null;
  const [overview, setOverview] = useState<WilmaOverview | null>(null);
  const [bulletins, setBulletins] = useState<WilmaBulletin[] | null>(null);
  const [selectedBulletinId, setSelectedBulletinId] = useState<number | null>(null);
  const [bulletinDetail, setBulletinDetail] = useState<WilmaBulletin | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);
  const [detailError, setDetailError] = useState<unknown>(null);
  const [detailReloadKey, setDetailReloadKey] = useState(0);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [reloadKey, setReloadKey] = useState(0);
  const [dateFilter, setDateFilter] = useState<DateFilter>("all");
  const [copied, setCopied] = useState(false);
  const [copyFailed, setCopyFailed] = useState(false);
  const [highlightedHomeworkId, setHighlightedHomeworkId] = useState<string | null>(null);
  const Icon = pageIcons[kind];

  useEffect(() => {
    setDateFilter("all");
    setSelectedBulletinId(null);
    setBulletinDetail(null);
    setDetailError(null);
  }, [kind]);

  useEffect(() => {
    if (!accountId || !isDesktopApp()) return;
    let active = true;
    setLoading(true);
    setError(null);
    setOverview(null);
    setBulletins(null);

    const load = kind === "announcements"
      ? getNativeBulletins(accountId).then((result) => {
          if (active) setBulletins(result);
        })
      : getNativeOverview(accountId).then((result) => {
          if (active) setOverview(result);
        });

    void load
      .catch((reason: unknown) => {
        if (active) setError(reason);
      })
      .finally(() => {
        if (active) setLoading(false);
      });

    return () => {
      active = false;
    };
  }, [accountId, kind, reloadKey]);

  useEffect(() => {
    if (
      kind !== "announcements" ||
      selectedBulletinId === null ||
      !accountId ||
      !isDesktopApp()
    ) {
      return;
    }

    let active = true;
    setDetailLoading(true);
    setDetailError(null);
    setBulletinDetail(null);
    void getNativeBulletin(accountId, selectedBulletinId)
      .then((result) => {
        if (active) setBulletinDetail(result);
      })
      .catch((reason: unknown) => {
        if (active) setDetailError(reason);
      })
      .finally(() => {
        if (active) setDetailLoading(false);
      });

    return () => {
      active = false;
    };
  }, [accountId, detailReloadKey, kind, selectedBulletinId]);

  const allHomework = useMemo(
    () => sortByDate(overview?.courses.flatMap((course) => course.homework) ?? []),
    [overview],
  );
  const allExams = useMemo(
    () => sortByDate(overview?.exams ?? []),
    [overview],
  );
  const homework = allHomework.filter(
    (item) => dateFilter === "all" || dateStatus(item.date) === dateFilter,
  );
  const exams = allExams.filter(
    (item) => dateFilter === "all" || dateStatus(item.date) === dateFilter,
  );
  const gradedExams = useMemo(
    () => allExams.filter(isGraded).sort((a, b) => b.date.localeCompare(a.date)),
    [allExams],
  );
  const courses = overview?.courses ?? [];
  const bulletinSections = bulletinsBySection(bulletins ?? []);

  useEffect(() => {
    const announcementId = routeState?.searchAnnouncementId;
    if (
      kind === "announcements" &&
      bulletins &&
      typeof announcementId === "number" &&
      Number.isSafeInteger(announcementId)
    ) {
      setSelectedBulletinId(announcementId);
      navigate(location.pathname, { replace: true, state: null });
      return;
    }

    const target = routeState?.searchHomework;
    if (kind !== "homework" || !overview || !target) return;

    setDateFilter("all");
    const homework = allHomework.find((item) =>
      item.date === target.date &&
      item.row === target.row &&
      item.group_id === target.groupId,
    );
    navigate(location.pathname, { replace: true, state: null });
    if (!homework) return;

    const targetId = homeworkDomId(homework);
    setHighlightedHomeworkId(targetId);
    const frame = window.requestAnimationFrame(() => {
      document.getElementById(targetId)?.scrollIntoView({
        behavior: "smooth",
        block: "center",
      });
    });
    return () => window.cancelAnimationFrame(frame);
  }, [allHomework, bulletins, kind, location.pathname, navigate, overview, routeState]);

  useEffect(() => {
    if (!highlightedHomeworkId) return;
    const timeout = window.setTimeout(() => setHighlightedHomeworkId(null), 3000);
    return () => window.clearTimeout(timeout);
  }, [highlightedHomeworkId]);

  const copyDiagnostics = async (
    failure: unknown = error,
    operation = "load school data",
  ) => {
    const cause = diagnosticCause(failure);
    const details = [
      "Wilma Desktop school data diagnostics",
      `View: ${t(`nav.${kind}`)}`,
      `Operation: ${operation}`,
      `Cause: ${diagnosticCauseLabel(cause)}`,
      "Account identifiers and school data are not included.",
    ].join("\n");
    try {
      await navigator.clipboard.writeText(details);
      setCopied(true);
      setCopyFailed(false);
    } catch {
      setCopied(false);
      setCopyFailed(true);
    }
  };

  if (!accountId || !isDesktopApp()) {
    return <p className="browser-preview-note">{t("schoolData.desktopRequired")}</p>;
  }

  const renderDateFilter = () => (
    <label className="school-data-filter">
      <span>{t("schoolData.filterByDate")}</span>
      <select
        value={dateFilter}
        onChange={(event) => setDateFilter(event.target.value as DateFilter)}
      >
        <option value="all">{t("schoolData.allDates")}</option>
        <option value="upcoming">{t("schoolData.upcoming")}</option>
        <option value="past">{t("schoolData.past")}</option>
      </select>
    </label>
  );

  return (
    <section className="school-data-page" aria-label={t(`nav.${kind}`)}>
      <div className="school-data-intro">
        <div className="school-data-intro-icon">
          <Icon size={20} aria-hidden="true" />
        </div>
        <div>
          <h2>{t(`schoolData.${kind}Title`)}</h2>
          <p>{t(`schoolData.${kind}Description`)}</p>
        </div>
        <button
          type="button"
          className="secondary-button school-data-refresh"
          onClick={() => setReloadKey((value) => value + 1)}
          disabled={loading}
          aria-label={t("schoolData.refresh")}
        >
          <RefreshCw size={15} aria-hidden="true" />
          {t("schoolData.refresh")}
        </button>
      </div>

      {loading ? (
        <div className="school-data-loading" role="status" aria-busy="true">
          <LoaderCircle size={18} className="is-spinning" aria-hidden="true" />
          <span>{t("schoolData.loading")}</span>
          <div className="school-data-skeletons">
            {[0, 1, 2].map((item) => <div className="skeleton" key={item} />)}
          </div>
        </div>
      ) : null}

      {error !== null ? (
        <section className="school-data-error" role="alert">
          <p>{t("schoolData.loadError")}</p>
          <p>{t(`schoolData.causes.${diagnosticCause(error)}`)}</p>
          <div>
            <button type="button" className="secondary-button" onClick={() => setReloadKey((value) => value + 1)}>
              <RefreshCw size={15} aria-hidden="true" />
              {t("schoolData.retry")}
            </button>
            <button type="button" className="secondary-button" onClick={() => void copyDiagnostics()}>
              <Copy size={15} aria-hidden="true" />
              {t("schoolData.copyDiagnostics")}
            </button>
            {copied ? <span role="status">{t("schoolData.diagnosticsCopied")}</span> : null}
            {copyFailed ? <span role="status">{t("schoolData.diagnosticsCopyFailed")}</span> : null}
          </div>
        </section>
      ) : null}

      {!loading && !error && overview ? (
        <>
          {(kind === "homework" || kind === "exams") ? (
            <div className="school-data-toolbar">
              <span>{t("schoolData.itemsCount", {
                count: kind === "homework" ? homework.length : exams.length,
              })}</span>
              {renderDateFilter()}
            </div>
          ) : null}

          {kind === "homework" ? (
            homework.length ? (
              <div className="school-data-card-grid">
                {homework.map((item, index) => (
                  <article
                    className={`school-data-card homework-card ${highlightedHomeworkId === homeworkDomId(item) ? "is-search-result" : ""}`}
                    id={homeworkDomId(item)}
                    key={`${item.group_id ?? "none"}-${item.row}-${item.date}-${index}`}
                  >
                    <div className="school-data-card-meta">
                      <span className={`school-data-status is-${dateStatus(item.date)}`}>
                        {t(`schoolData.${dateStatus(item.date)}`)}
                      </span>
                      <time dateTime={item.date}>{formatDate(item.date, i18n.language)}</time>
                    </div>
                    <h3>{item.subject || item.course || t("schoolData.homeworkTitle")}</h3>
                    <p className="school-data-card-body">{item.text || t("schoolData.noDescription")}</p>
                    <div className="school-data-card-footer">
                      <BookOpen size={14} aria-hidden="true" />
                      <span>{item.course || t("schoolData.noCourse")}</span>
                    </div>
                  </article>
                ))}
              </div>
            ) : <p className="school-data-empty">{t(dateFilter === "all" ? "schoolData.noHomework" : "schoolData.noFilteredItems")}</p>
          ) : null}

          {kind === "exams" ? (
            exams.length ? (
              <div className="school-data-card-grid">
                {exams.map((exam) => (
                  <article className="school-data-card exam-card" key={exam.id}>
                    <div className="school-data-card-meta">
                      <span className={`school-data-status is-${dateStatus(exam.date)}`}>
                        {t(`schoolData.${dateStatus(exam.date)}`)}
                      </span>
                      <time dateTime={exam.date}>{formatDate(exam.date, i18n.language)}</time>
                    </div>
                    <h3>{exam.name || exam.subject || t("schoolData.examTitle")}</h3>
                    <p className="school-data-card-subtitle">{exam.subject || exam.course || t("schoolData.noCourse")}</p>
                    {exam.info ? <p className="school-data-card-body">{exam.info}</p> : null}
                    <div className="school-data-card-footer">
                      <BookOpen size={14} aria-hidden="true" />
                      <span>{exam.course || t("schoolData.noCourse")}</span>
                      {exam.teachers.length ? (
                        <span className="school-data-teacher">
                          {exam.teachers.map((teacher) => teacher.name || teacher.code).filter(Boolean).join(", ")}
                        </span>
                      ) : null}
                    </div>
                  </article>
                ))}
              </div>
            ) : <p className="school-data-empty">{t(dateFilter === "all" ? "schoolData.noExams" : "schoolData.noFilteredItems")}</p>
          ) : null}

          {kind === "grades" ? (
            gradedExams.length ? (
              <div className="school-data-card-grid">
                {gradedExams.map((exam) => (
                  <article className="school-data-card grade-card" key={exam.id}>
                    <div className="school-data-card-meta">
                      <time dateTime={exam.date}>{formatDate(exam.date, i18n.language)}</time>
                      <span className="school-data-grade">{exam.grade || exam.verbal_grade}</span>
                    </div>
                    <h3>{exam.name || exam.subject || t("schoolData.examTitle")}</h3>
                    <p className="school-data-card-subtitle">{exam.subject || exam.course || t("schoolData.noCourse")}</p>
                    {exam.grade && exam.verbal_grade ? (
                      <p className="school-data-card-body">{exam.verbal_grade}</p>
                    ) : null}
                    <div className="school-data-card-footer">
                      <GraduationCap size={15} aria-hidden="true" />
                      <span>{exam.course || t("schoolData.noCourse")}</span>
                    </div>
                  </article>
                ))}
              </div>
            ) : <p className="school-data-empty">{t("schoolData.noGrades")}</p>
          ) : null}

          {kind === "courses" ? (
            courses.length ? (
              <div className="school-data-card-grid course-card-grid">
                {courses.map((course) => (
                  <CourseCard course={course} key={course.id} />
                ))}
              </div>
            ) : <p className="school-data-empty">{t("schoolData.noCourses")}</p>
          ) : null}

          {overview.skipped_invalid_courses + overview.skipped_invalid_exams + overview.skipped_invalid_homework > 0 ? (
            <p className="school-data-note" role="status">
              {t("schoolData.skippedItems", {
                count: overview.skipped_invalid_courses + overview.skipped_invalid_exams + overview.skipped_invalid_homework,
              })}
            </p>
          ) : null}
        </>
      ) : null}

      {!loading && !error && bulletins ? (
        selectedBulletinId !== null ? (
          <AnnouncementDetail
            summary={bulletins.find((item) => item.id === selectedBulletinId)}
            bulletin={bulletinDetail}
            loading={detailLoading}
            error={detailError}
            copied={copied}
            copyFailed={copyFailed}
            language={i18n.language}
            schoolUrl={schoolUrl}
            onBack={() => {
              setSelectedBulletinId(null);
              setBulletinDetail(null);
              setDetailError(null);
            }}
            onRetry={() => setDetailReloadKey((value) => value + 1)}
            onCopyDiagnostics={() =>
              void copyDiagnostics(detailError, "load announcement text")
            }
          />
        ) : bulletins.length ? (
          <div className="school-announcements">
            {bulletinSections.map(({ section, items }) => (
              <section className="school-announcement-section" key={section ?? "other"}>
                <h2>{t(`schoolData.bulletinSection.${section ?? "other"}`)}</h2>
                <div className="school-data-card-grid">
                  {items.map((bulletin) => (
                    <article className="school-data-card announcement-card" key={bulletin.id}>
                      <div className="school-data-card-meta">
                        {bulletin.date ? (
                          <time dateTime={bulletin.date}>{formatDate(bulletin.date, i18n.language)}</time>
                        ) : <span>{t("schoolData.dateNotProvided")}</span>}
                        {bulletin.author ? <span>{bulletin.author}</span> : null}
                      </div>
                      <h3>
                        <button
                          type="button"
                          className="school-announcement-open"
                          onClick={() => setSelectedBulletinId(bulletin.id)}
                        >
                          {bulletin.title || t("schoolData.announcementTitle")}
                        </button>
                      </h3>
                      {bulletin.content ? <p className="school-data-card-body">{bulletin.content}</p> : null}
                      {bulletin.audience ? (
                        <div className="school-data-card-footer">
                          <Users size={14} aria-hidden="true" />
                          <span>{bulletin.audience}</span>
                        </div>
                      ) : null}
                    </article>
                  ))}
                </div>
              </section>
            ))}
          </div>
        ) : <p className="school-data-empty">{t("schoolData.noAnnouncements")}</p>
      ) : null}
    </section>
  );
}

function AnnouncementDetail({
  summary,
  bulletin,
  loading,
  error,
  copied,
  copyFailed,
  language,
  schoolUrl,
  onBack,
  onRetry,
  onCopyDiagnostics,
}: {
  summary: WilmaBulletin | undefined;
  bulletin: WilmaBulletin | null;
  loading: boolean;
  error: unknown;
  copied: boolean;
  copyFailed: boolean;
  language: string;
  schoolUrl: string | null;
  onBack: () => void;
  onRetry: () => void;
  onCopyDiagnostics: () => void;
}) {
  const { t } = useTranslation();
  const current = bulletin ?? summary;
  const [linkTarget, setLinkTarget] = useState<string | null>(null);
  const [linkError, setLinkError] = useState(false);

  const confirmExternalLink = async () => {
    if (!linkTarget) return;
    setLinkError(false);
    try {
      if (isDesktopApp()) {
        await openUrl(linkTarget);
      } else {
        window.open(linkTarget, "_blank", "noopener,noreferrer");
      }
      setLinkTarget(null);
    } catch {
      setLinkError(true);
    }
  };

  const markdownComponents = {
    a: ({ href, children }: { href?: string; children?: ReactNode }) => {
      const target = safeTarget(href, schoolUrl);
      if (!target) return <span>{children}</span>;
      return (
        <a
          href={target}
          rel="noreferrer"
          onClick={(event) => {
            event.preventDefault();
            setLinkTarget(target);
            setLinkError(false);
          }}
        >
          {children}
        </a>
      );
    },
    img: () => null,
  };

  return (
    <article className="school-announcement-detail">
      <button type="button" className="secondary-button" onClick={onBack}>
        <ArrowLeft size={15} aria-hidden="true" />
        {t("schoolData.backToAnnouncements")}
      </button>
      {current ? (
        <header>
          <h2>{current.title || t("schoolData.announcementTitle")}</h2>
          <div className="school-announcement-detail-meta">
            {current.date ? (
              <time dateTime={current.date}>{formatDate(current.date, language)}</time>
            ) : null}
            {current.author ? <span>{current.author}</span> : null}
            {current.audience ? <span>{current.audience}</span> : null}
          </div>
        </header>
      ) : null}
      {loading ? (
        <div className="school-data-loading" role="status" aria-busy="true">
          <LoaderCircle size={18} className="is-spinning" aria-hidden="true" />
          <span>{t("schoolData.loadingAnnouncement")}</span>
        </div>
      ) : null}
      {error !== null ? (
        <section className="school-data-error" role="alert">
          <p>{t("schoolData.announcementLoadError")}</p>
          <p>{t(`schoolData.causes.${diagnosticCause(error)}`)}</p>
          <div>
            <button type="button" className="secondary-button" onClick={onRetry}>
              <RefreshCw size={15} aria-hidden="true" />
              {t("schoolData.retry")}
            </button>
            <button type="button" className="secondary-button" onClick={onCopyDiagnostics}>
              <Copy size={15} aria-hidden="true" />
              {t("schoolData.copyDiagnostics")}
            </button>
            {copied ? <span role="status">{t("schoolData.diagnosticsCopied")}</span> : null}
            {copyFailed ? <span role="status">{t("schoolData.diagnosticsCopyFailed")}</span> : null}
          </div>
        </section>
      ) : null}
      {!loading && error === null ? (
        bulletin?.content ? (
          <div className="school-announcement-content">
            <ReactMarkdown remarkPlugins={[remarkGfm]} components={markdownComponents}>
              {bulletin.content}
            </ReactMarkdown>
          </div>
        ) : (
          <p className="school-data-empty">{t("schoolData.noAnnouncementText")}</p>
        )
      ) : null}
      {linkTarget ? (
        <div className="message-dialog-backdrop">
          <section
            className="message-dialog"
            role="dialog"
            aria-modal="true"
            aria-labelledby="announcement-link-confirm-title"
          >
            <p className="eyebrow">{t("messages.openLink")}</p>
            <h2 id="announcement-link-confirm-title">{t("messages.linkConfirmTitle")}</h2>
            <p>{t("messages.linkConfirmBody")}</p>
            <code className="message-link-destination">{linkTarget}</code>
            {linkError ? (
              <p className="message-inline-error" role="alert">{t("messages.linkOpenFailed")}</p>
            ) : null}
            <div className="message-dialog-actions">
              <button
                className="secondary-button"
                type="button"
                onClick={() => setLinkTarget(null)}
              >
                {t("messages.cancel")}
              </button>
              <button
                className="primary-button"
                type="button"
                onClick={() => void confirmExternalLink()}
              >
                {t("messages.confirmOpen")}
              </button>
            </div>
          </section>
        </div>
      ) : null}
    </article>
  );
}

function CourseCard({ course }: { course: WilmaCourse }) {
  const { t, i18n } = useTranslation();
  const courseTitle = course.caption || course.name || course.code || t("schoolData.course");
  const dates = [course.start_date, course.end_date]
    .filter((date): date is string => Boolean(date))
    .map((date) => formatDate(date, i18n.language));
  const teachers = course.teachers.map((teacher) => teacher.name || teacher.code).filter(Boolean);

  return (
    <article className="school-data-card course-card">
      <div className="school-data-card-meta">
        <span className={`school-data-status ${course.active ? "is-upcoming" : "is-neutral"}`}>
          {t(course.active ? "schoolData.courseActive" : "schoolData.courseNotActive")}
        </span>
        {course.code ? <span className="school-data-course-code">{course.code}</span> : null}
      </div>
      <h3>{courseTitle}</h3>
      {course.name && course.caption && course.name !== course.caption ? (
        <p className="school-data-card-subtitle">{course.name}</p>
      ) : null}
      {teachers.length ? (
        <p className="school-data-card-body">
          <span className="school-data-inline-label">{t("schoolData.teachers")}: </span>
          {teachers.join(", ")}
        </p>
      ) : null}
      {dates.length ? (
        <p className="school-data-card-body">
          <CalendarDays size={14} aria-hidden="true" />
          <span>{dates.join(" – ")}</span>
        </p>
      ) : null}
      <div className="school-data-card-footer">
        <span>{t("schoolData.homeworkCount", { count: course.homework.length })}</span>
        <span>{t("schoolData.examCount", { count: course.exams.length })}</span>
      </div>
    </article>
  );
}
