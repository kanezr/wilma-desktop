import { useRef, useState } from "react";
import type { FormEvent } from "react";
import { ArrowUpRight, LoaderCircle, Search } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import {
  getNativeBulletin,
  getNativeBulletins,
  getNativeOverview,
  isDesktopApp,
  searchCachedMessages,
} from "../lib/tauri";
import type {
  CachedMessageSearchResult,
  WilmaBulletin,
  WilmaHomework,
  WilmaOverview,
} from "../lib/tauri";
import { matchesFullText, searchExcerpt } from "../lib/fullTextSearch";

type SearchCategory = "message" | "announcement" | "homework";

type SearchTarget =
  | {
      type: "message";
      message: {
        id: string;
        subject: string;
        sender: string;
        timestamp: string | null;
        excerpt: string;
      };
    }
  | { type: "announcement"; id: number }
  | { type: "homework"; date: string; row: number; groupId: number | null };

interface SearchResult {
  category: SearchCategory;
  key: string;
  title: string;
  detail: string;
  date: string | null;
  excerpt: string;
  target: SearchTarget;
}

interface CachedSchoolData {
  accountId: string;
  bulletins: WilmaBulletin[];
  homework: WilmaHomework[];
  partial: boolean;
  hasAvailableSource: boolean;
}

function messageResult(
  message: CachedMessageSearchResult,
  query: string,
): SearchResult {
  return {
    category: "message",
    key: message.id,
    title: message.subject,
    detail: message.sender,
    date: message.timestamp,
    excerpt: message.excerpt || searchExcerpt(message.subject, query),
    target: {
      type: "message",
      message: {
        id: message.id,
        subject: message.subject,
        sender: message.sender,
        timestamp: message.timestamp,
        excerpt: message.excerpt,
      },
    },
  };
}

function announcementResult(
  bulletin: WilmaBulletin,
  query: string,
): SearchResult | null {
  const fields = [bulletin.title, bulletin.author, bulletin.audience, bulletin.content];
  if (!matchesFullText(query, fields)) return null;
  return {
    category: "announcement",
    key: String(bulletin.id),
    title: bulletin.title,
    detail: bulletin.author ?? "",
    date: bulletin.date,
    excerpt: searchExcerpt(bulletin.content || bulletin.title, query),
    target: { type: "announcement", id: bulletin.id },
  };
}

function homeworkResult(
  homework: WilmaHomework,
  index: number,
  query: string,
): SearchResult | null {
  const fields = [homework.subject, homework.course, homework.text];
  if (!matchesFullText(query, fields)) return null;
  return {
    category: "homework",
    key: `${homework.group_id ?? "none"}-${homework.row}-${homework.date}-${index}`,
    title: homework.subject || homework.course,
    detail: homework.course,
    date: homework.date,
    excerpt: searchExcerpt(homework.text, query),
    target: {
      type: "homework",
      date: homework.date,
      row: homework.row,
      groupId: homework.group_id,
    },
  };
}

export function SearchPage({ accountId }: { accountId: string | null }) {
  const { t, i18n } = useTranslation();
  const navigate = useNavigate();
  const [query, setQuery] = useState("");
  const [submittedQuery, setSubmittedQuery] = useState("");
  const [results, setResults] = useState<SearchResult[]>([]);
  const [loading, setLoading] = useState(false);
  const [partial, setPartial] = useState(false);
  const [error, setError] = useState(false);
  const schoolDataCache = useRef<CachedSchoolData | null>(null);

  const openResult = (result: SearchResult) => {
    if (result.target.type === "message") {
      navigate("/messages", { state: { searchMessage: result.target.message } });
    } else if (result.target.type === "announcement") {
      navigate("/announcements", { state: { searchAnnouncementId: result.target.id } });
    } else {
      navigate("/homework", {
        state: {
          searchHomework: {
            date: result.target.date,
            row: result.target.row,
            groupId: result.target.groupId,
          },
        },
      });
    }
  };

  const search = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const term = query.trim();
    if (!accountId || !term || term.length > 200 || loading) return;

    setSubmittedQuery(term);
    setLoading(true);
    setPartial(false);
    setError(false);
    setResults([]);

    const messageRequest = searchCachedMessages(accountId, term);
    let cachedData = schoolDataCache.current;
    if (!cachedData || cachedData.accountId !== accountId) {
      const [bulletinsResult, overviewResult] = await Promise.allSettled([
        getNativeBulletins(accountId),
        getNativeOverview(accountId),
      ]);
      const bulletins = bulletinsResult.status === "fulfilled" ? bulletinsResult.value : [];
      const overview = overviewResult.status === "fulfilled" ? overviewResult.value : null;
      const details = await Promise.allSettled(
        bulletins.map((bulletin) => getNativeBulletin(accountId, bulletin.id)),
      );
      const fullBulletins = details.map((result, index) =>
        result.status === "fulfilled" ? result.value : bulletins[index],
      );
      const homework = overview
        ? overview.courses.flatMap((course) => course.homework)
        : [];
      cachedData = {
        accountId,
        bulletins: fullBulletins,
        homework,
        partial:
          bulletinsResult.status === "rejected" ||
          overviewResult.status === "rejected" ||
          details.some((result) => result.status === "rejected"),
        hasAvailableSource:
          bulletinsResult.status === "fulfilled" || overviewResult.status === "fulfilled",
      };
      schoolDataCache.current = cachedData;
    }

    const [messagesResult] = await Promise.allSettled([messageRequest]);
    const messagesAvailable = messagesResult.status === "fulfilled";
    setPartial(cachedData.partial || !messagesAvailable);
    if (!messagesAvailable && !cachedData.hasAvailableSource) {
      setError(true);
      setLoading(false);
      return;
    }

    const messages = messagesResult.status === "fulfilled" ? messagesResult.value : [];
    const matches = [
      ...messages.map((message) => messageResult(message, term)),
      ...cachedData.bulletins
        .map((bulletin) => announcementResult(bulletin, term))
        .filter((result): result is SearchResult => result !== null),
      ...cachedData.homework
        .map((item, index) => homeworkResult(item, index, term))
        .filter((result): result is SearchResult => result !== null),
    ];
    setResults(matches);
    setLoading(false);
  };

  if (!accountId || !isDesktopApp()) {
    return <p className="browser-preview-note">{t("fullTextSearch.desktopRequired")}</p>;
  }

  const categories: SearchCategory[] = ["message", "announcement", "homework"];
  const dateLabel = (date: string | null) => {
    if (!date) return "";
    const parsed = new Date(`${date.slice(0, 10)}T12:00:00`);
    if (Number.isNaN(parsed.getTime())) return date;
    return new Intl.DateTimeFormat(i18n.language, {
      day: "numeric",
      month: "short",
      year: "numeric",
    }).format(parsed);
  };

  return (
    <section className="full-text-search">
      <form className="full-text-search-form" onSubmit={(event) => void search(event)}>
        <label>
          <span>{t("fullTextSearch.queryLabel")}</span>
          <input
            type="search"
            value={query}
            maxLength={200}
            onChange={(event) => setQuery(event.target.value)}
            placeholder={t("fullTextSearch.placeholder")}
          />
        </label>
        <button className="primary-button" type="submit" disabled={loading || !query.trim()}>
          {loading ? (
            <LoaderCircle size={16} className="is-spinning" aria-hidden="true" />
          ) : (
            <Search size={16} aria-hidden="true" />
          )}
          {t(loading ? "fullTextSearch.searching" : "fullTextSearch.search")}
        </button>
      </form>
      <p className="full-text-search-help">{t("fullTextSearch.help")}</p>
      {partial ? (
        <p className="school-data-note" role="status">{t("fullTextSearch.partialResults")}</p>
      ) : null}
      {error ? (
        <p className="attendance-error-message" role="alert">{t("fullTextSearch.error")}</p>
      ) : null}
      {submittedQuery && !loading && !error ? (
        <div className="full-text-search-results" aria-live="polite">
          <p className="full-text-search-count">
            {t("fullTextSearch.resultCount", { count: results.length, query: submittedQuery })}
          </p>
          {categories.map((category) => {
            const categoryResults = results.filter((result) => result.category === category);
            if (!categoryResults.length) return null;
            return (
              <section className="full-text-search-category" key={category}>
                <h2>{t(`fullTextSearch.categories.${category}`)}</h2>
                <div>
                  {categoryResults.map((result) => (
                    <button
                      className="full-text-search-result"
                      key={result.key}
                      type="button"
                      onClick={() => openResult(result)}
                    >
                      <span className="full-text-search-result-heading">
                        <span className="full-text-search-result-title">
                          {result.title || t(`fullTextSearch.categories.${category}`)}
                        </span>
                        <span>{dateLabel(result.date)}</span>
                        <ArrowUpRight size={15} aria-hidden="true" />
                      </span>
                      {result.detail ? <span className="full-text-search-result-detail">{result.detail}</span> : null}
                      {result.excerpt ? <span className="full-text-search-result-excerpt">{result.excerpt}</span> : null}
                    </button>
                  ))}
                </div>
              </section>
            );
          })}
          {!results.length ? <p className="school-data-empty">{t("fullTextSearch.noResults")}</p> : null}
        </div>
      ) : null}
    </section>
  );
}
