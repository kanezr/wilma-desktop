import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { FormEvent, ReactNode } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  ArrowLeft,
  Copy,
  ExternalLink,
  Inbox,
  LoaderCircle,
  Mail,
  Printer,
  RefreshCw,
  Search,
  Send,
  Star,
  Trash2,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { useLocation, useNavigate } from "react-router-dom";
import {
  loadMessageAnnotations,
  saveMessageAnnotations,
} from "../lib/messageAnnotations";
import type { LocalMessageAnnotation } from "../lib/messageAnnotations";
import {
  getNativeMessage,
  getNativeMessages,
  isDesktopApp,
} from "../lib/tauri";
import type {
  WilmaMessage,
  WilmaMessageFolder,
  WilmaMessageList,
  WilmaPrintableMessage,
} from "../lib/tauri";

type MessageViewFolder = WilmaMessageFolder | "starred";

interface SearchMessageTarget {
  id: string;
  subject: string;
  sender: string;
  timestamp: string | null;
  excerpt: string;
}

interface MessagesRouteState {
  searchMessage?: SearchMessageTarget;
}

const remoteFolders: WilmaMessageFolder[] = [
  "inbox",
  "archive",
  "outbox",
  "drafts",
  "appointments",
];

const folders: { id: MessageViewFolder; icon: typeof Inbox }[] = [
  { id: "starred", icon: Star },
  { id: "inbox", icon: Inbox },
  { id: "archive", icon: Trash2 },
  { id: "outbox", icon: Send },
  { id: "drafts", icon: Mail },
  { id: "appointments", icon: ExternalLink },
];

const ROW_HEIGHT = 128;
const OVERSCAN_ROWS = 4;
const EMPTY_ANNOTATION: LocalMessageAnnotation = { starred: false, labels: [] };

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

function safeImageTarget(src: string | undefined, schoolUrl: string | null): string | null {
  const target = safeTarget(src, schoolUrl);
  if (!target) return null;
  const protocol = new URL(target).protocol;
  return protocol === "https:" || protocol === "http:" ? target : null;
}

function formatDate(value: string | null, language: string): string {
  if (!value) return "";
  const parsed = new Date(value.replace(" ", "T"));
  if (Number.isNaN(parsed.getTime())) return value;
  return new Intl.DateTimeFormat(language, {
    dateStyle: "medium",
    timeStyle: "short",
  }).format(parsed);
}

function messageTimestampValue(value: string | null): number {
  if (!value) return 0;
  const timestamp = new Date(value.replace(" ", "T")).getTime();
  return Number.isNaN(timestamp) ? 0 : timestamp;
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

function diagnosticCause(error: unknown): string {
  const message = diagnosticErrorText(error).toLowerCase();
  if (message.includes("unsupported structure")) return "unsupported printable structure";
  if (message.includes("larger than") || message.includes("size limit")) {
    return "message exceeded size limit";
  }
  if (message.includes("valid utf-8")) return "invalid message encoding";
  if (message.includes("http status")) return "Wilma returned an HTTP error";
  if (
    message.includes("connection") ||
    message.includes("request failed") ||
    message.includes("response could not be read")
  ) {
    return "network request failed";
  }
  if (message.includes("denied access")) return "Wilma denied access";
  if (
    message.includes("session") ||
    message.includes("not logged in") ||
    message.includes("not authenticated") ||
    message.includes("credentials missing")
  ) {
    return "Wilma session is unavailable";
  }
  if (
    message.includes("cache") ||
    message.includes("database") ||
    message.includes("sqlite") ||
    message.includes("local account data operation")
  ) {
    return "local message cache failed";
  }
  if (message.includes("unexpected response")) return "Wilma returned an unexpected response";
  if (message.includes("account identifier")) return "Wilma account identifier is unavailable";
  if (message.includes("invalid user identifier")) return "selected Wilma role is invalid";
  if (message.includes("html parser")) return "message parser initialization failed";
  if (message.includes("invalid account") || message.includes("account does not exist")) {
    return "school account is unavailable";
  }
  return "unrecognized native error format";
}

function selectedMessageText(message: WilmaMessage, t: (key: string) => string): string {
  return message.Subject.trim() || t("messages.noSubject");
}

export function MessagesPage({
  accountId,
  schoolUrl,
  readNoticeDisabled,
  noticePreferenceError,
  onNeverShowReadNotice,
}: {
  accountId: string | null;
  schoolUrl: string | null;
  readNoticeDisabled: boolean;
  noticePreferenceError: boolean;
  onNeverShowReadNotice: () => boolean;
}) {
  const { t, i18n } = useTranslation();
  const location = useLocation();
  const navigate = useNavigate();
  const searchMessage = (location.state as MessagesRouteState | null)?.searchMessage;
  const [folder, setFolder] = useState<MessageViewFolder>("inbox");
  const [messages, setMessages] = useState<WilmaMessage[]>([]);
  const [selectedId, setSelectedId] = useState<number | null>(null);
  const [content, setContent] = useState<WilmaPrintableMessage | null>(null);
  const [listError, setListError] = useState(false);
  const [listErrorCause, setListErrorCause] = useState<unknown>(null);
  const [listErrorSource, setListErrorSource] = useState<WilmaMessageFolder | null>(null);
  const [listPartialErrorFolders, setListPartialErrorFolders] = useState<WilmaMessageFolder[]>([]);
  const [contentError, setContentError] = useState<unknown>(null);
  const [listLoading, setListLoading] = useState(false);
  const [contentLoading, setContentLoading] = useState(false);
  const [query, setQuery] = useState("");
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(600);
  const [pendingId, setPendingId] = useState<number | null>(null);
  const [imagesAllowed, setImagesAllowed] = useState(false);
  const [linkTarget, setLinkTarget] = useState<string | null>(null);
  const [linkError, setLinkError] = useState(false);
  const [copyState, setCopyState] = useState<"idle" | "copied" | "failed">("idle");
  const [textCopied, setTextCopied] = useState(false);
  const [messageSearch, setMessageSearch] = useState("");
  const [searchMatchIndex, setSearchMatchIndex] = useState(0);
  const [mobileShowingReader, setMobileShowingReader] = useState(false);
  const [annotations, setAnnotations] = useState<Record<string, LocalMessageAnnotation>>({});
  const [annotationsReady, setAnnotationsReady] = useState(false);
  const [annotationError, setAnnotationError] = useState(false);
  const [labelDraft, setLabelDraft] = useState("");
  const listRequest = useRef(0);
  const bodyRequest = useRef(0);
  const loadedList = useRef(false);
  const handledSearchMessage = useRef(false);
  const listViewport = useRef<HTMLDivElement>(null);
  const markdownContent = useRef<HTMLDivElement>(null);

  useEffect(() => {
    setAnnotations({});
    setAnnotationsReady(false);
    setAnnotationError(false);
    setLabelDraft("");
    if (!accountId) return;

    try {
      setAnnotations(loadMessageAnnotations(window.localStorage, accountId));
      setAnnotationsReady(true);
    } catch (error) {
      console.error("Could not load local message annotations.", error);
      setAnnotationError(true);
    }
  }, [accountId]);

  const loadList = useCallback(async () => {
    if (!accountId || !isDesktopApp()) return;
    loadedList.current = false;
    const request = ++listRequest.current;
    setListLoading(true);
    setListError(false);
    setListErrorCause(null);
    setListErrorSource(null);
    setListPartialErrorFolders([]);
    try {
      const requestedFolders =
        folder === "starred" ? remoteFolders : [folder];
      const results: WilmaMessageList[] = [];
      const failedFolders: WilmaMessageFolder[] = [];
      let firstFailure: unknown = null;
      let firstFailureFolder: WilmaMessageFolder | null = null;
      let hasFailure = false;
      for (const requestedFolder of requestedFolders) {
        try {
          results.push(
            await getNativeMessages(
              accountId,
              folder === "inbox" && requestedFolder === "inbox",
              requestedFolder,
            ),
          );
        } catch (error) {
          if (folder !== "starred") throw error;
          failedFolders.push(requestedFolder);
          if (!hasFailure) {
            firstFailure = error;
            firstFailureFolder = requestedFolder;
            hasFailure = true;
          }
        }
      }
      if (folder === "starred" && results.length === 0) {
        if (request === listRequest.current) {
          setListError(true);
          setListErrorCause(firstFailure);
          setListErrorSource(firstFailureFolder);
        }
        return;
      }
      const uniqueMessages = new Map<number, WilmaMessage>();
      for (const result of results) {
        for (const message of result.messages) {
          uniqueMessages.set(message.Id, message);
        }
      }
      const loadedMessages = [...uniqueMessages.values()].sort((left, right) => {
        return (
          messageTimestampValue(right.TimeStamp) -
          messageTimestampValue(left.TimeStamp)
        );
      });
      if (request === listRequest.current) {
        setMessages(loadedMessages);
        setListPartialErrorFolders(failedFolders);
      }
    } catch (error) {
      if (request === listRequest.current) {
        setListError(true);
        setListErrorCause(error);
        setListErrorSource(null);
      }
    } finally {
      if (request === listRequest.current) {
        loadedList.current = true;
        setListLoading(false);
      }
    }
  }, [accountId, folder]);

  useEffect(() => {
    bodyRequest.current += 1;
    loadedList.current = false;
    setContentLoading(false);
    setMessages([]);
    setSelectedId(null);
    setContent(null);
    setContentError(null);
    setQuery("");
    setScrollTop(0);
    if (listViewport.current) listViewport.current.scrollTop = 0;
    void loadList();
  }, [loadList]);

  useEffect(() => {
    const element = listViewport.current;
    if (!element) return;
    const resizeObserver = new ResizeObserver(() => {
      setViewportHeight(element.clientHeight);
    });
    resizeObserver.observe(element);
    setViewportHeight(element.clientHeight);
    return () => resizeObserver.disconnect();
  }, []);

  const openMessage = useCallback(
    async (messageId: number) => {
      if (!accountId) return;
      const request = ++bodyRequest.current;
      setSelectedId(messageId);
      setContent(null);
      setContentError(null);
      setImagesAllowed(false);
      setMessageSearch("");
      setSearchMatchIndex(0);
      setTextCopied(false);
      setMobileShowingReader(true);
      setContentLoading(true);
      try {
        const result = await getNativeMessage(accountId, messageId);
        if (request === bodyRequest.current) {
          setContent(result);
          setMessages((current) =>
            current.map((message) =>
              message.Id === messageId ? { ...message, Status: 0 } : message,
            ),
          );
        }
      } catch (error) {
        if (request === bodyRequest.current) setContentError(error);
      } finally {
        if (request === bodyRequest.current) setContentLoading(false);
      }
    },
    [accountId],
  );

  const requestOpen = useCallback((messageId: number) => {
    setCopyState("idle");
    if (!readNoticeDisabled) {
      setPendingId(messageId);
      return;
    }
    void openMessage(messageId);
  }, [openMessage, readNoticeDisabled]);

  useEffect(() => {
    if (!searchMessage || handledSearchMessage.current || !accountId || !loadedList.current) {
      return;
    }

    handledSearchMessage.current = true;
    const messageId = Number(searchMessage.id);
    if (Number.isSafeInteger(messageId) && messageId >= 0) {
      setMessages((current) => current.some((message) => message.Id === messageId)
        ? current
        : [...current, {
            Id: messageId,
            Subject: searchMessage.subject,
            TimeStamp: searchMessage.timestamp,
            Sender: searchMessage.sender,
            Status: null,
            CachedPreview: searchMessage.excerpt,
          }]);
      requestOpen(messageId);
    }
    navigate(location.pathname, { replace: true, state: null });
  }, [accountId, location.pathname, listLoading, navigate, requestOpen, searchMessage]);

  const confirmOpen = () => {
    if (pendingId === null) return;
    const messageId = pendingId;
    setPendingId(null);
    void openMessage(messageId);
  };

  const filteredMessages = useMemo(() => {
    const normalized = query.trim().toLocaleLowerCase(i18n.language);
    const folderMessages =
      folder === "starred"
        ? messages.filter((message) => annotations[String(message.Id)]?.starred)
        : messages;
    if (!normalized) return folderMessages;
    return folderMessages.filter((message) => {
      const fields = [
        message.Subject,
        message.Sender,
        message.CachedPreview ?? "",
        ...(folder === "starred"
          ? annotations[String(message.Id)]?.labels ?? []
          : []),
      ];
      return fields.some((value) =>
        value.toLocaleLowerCase(i18n.language).includes(normalized),
      );
    });
  }, [annotations, folder, i18n.language, messages, query]);

  const startIndex = Math.max(
    0,
    Math.floor(scrollTop / ROW_HEIGHT) - OVERSCAN_ROWS,
  );
  const visibleCount =
    Math.ceil(viewportHeight / ROW_HEIGHT) + OVERSCAN_ROWS * 2;
  const visibleMessages = filteredMessages.slice(startIndex, startIndex + visibleCount);
  const selectedMessage = messages.find((message) => message.Id === selectedId) ?? null;
  const selectedAnnotation = selectedMessage
    ? annotations[String(selectedMessage.Id)] ?? EMPTY_ANNOTATION
    : EMPTY_ANNOTATION;
  const updateAnnotation = (
    messageId: number,
    annotation: LocalMessageAnnotation,
  ) => {
    if (!accountId || !annotationsReady) return;
    const next = { ...annotations, [String(messageId)]: annotation };
    try {
      saveMessageAnnotations(window.localStorage, accountId, next);
      setAnnotations(next);
      setAnnotationError(false);
    } catch (error) {
      console.error("Could not save local message annotations.", error);
      setAnnotationError(true);
    }
  };
  const toggleStar = (messageId: number) => {
    const current = annotations[String(messageId)] ?? EMPTY_ANNOTATION;
    updateAnnotation(messageId, { ...current, starred: !current.starred });
  };
  const addLabel = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (!selectedMessage) return;
    const label = labelDraft.trim();
    if (!label) return;
    const duplicate = selectedAnnotation.labels.some(
      (existing) => existing.toLocaleLowerCase(i18n.language) === label.toLocaleLowerCase(i18n.language),
    );
    if (!duplicate) {
      updateAnnotation(selectedMessage.Id, {
        ...selectedAnnotation,
        labels: [...selectedAnnotation.labels, label],
      });
    }
    setLabelDraft("");
  };
  const removeLabel = (labelToRemove: string) => {
    if (!selectedMessage) return;
    updateAnnotation(selectedMessage.Id, {
      ...selectedAnnotation,
      labels: selectedAnnotation.labels.filter((label) => label !== labelToRemove),
    });
  };
  const allMessageMarkdown = content
    ? [content.markdown, ...content.replies.map((reply) => reply.markdown)].join("\n")
    : "";
  const hasRemoteImages = allMessageMarkdown.includes("![");
  const searchMatchCount = useMemo(() => {
    const queryText = messageSearch.trim().toLocaleLowerCase(i18n.language);
    if (!queryText || !content) return 0;
    const text = [content.markdown, ...content.replies.map((reply) => reply.markdown)]
      .join("\n")
      .toLocaleLowerCase(i18n.language);
    let count = 0;
    let offset = 0;
    while ((offset = text.indexOf(queryText, offset)) !== -1) {
      count += 1;
      offset += queryText.length;
    }
    return count;
  }, [content, i18n.language, messageSearch]);

  const copyDiagnostics = async () => {
    const message = contentError ? t("messages.loadError") : t("messages.listError");
    const cause = contentError
      ? diagnosticCause(contentError)
      : listErrorCause
        ? diagnosticCause(listErrorCause)
        : "message list request failed";
    const diagnostics = [
      "Wilma Desktop message reader diagnostics",
      "Diagnostic version: 3",
      `Operation: ${message}`,
      `Folder: ${folder}`,
      ...(listErrorSource ? [`Source folder: ${listErrorSource}`] : []),
      `Cause: ${cause}`,
      "Message contents, account identifiers, and credentials are not included.",
    ].join("\n");
    try {
      await navigator.clipboard.writeText(diagnostics);
      setCopyState("copied");
    } catch {
      setCopyState("failed");
    }
  };

  const copyMessageText = async () => {
    if (!markdownContent.current) return;
    try {
      await navigator.clipboard.writeText(markdownContent.current.innerText);
      setTextCopied(true);
    } catch {
      setTextCopied(false);
    }
  };

  const moveToSearchMatch = (direction: -1 | 1) => {
    const queryText = messageSearch.trim().toLocaleLowerCase(i18n.language);
    const root = markdownContent.current;
    if (!queryText || !root) return;
    const candidates = Array.from(
      root.querySelectorAll<HTMLElement>("p, li, blockquote, th, td, h1, h2, h3, h4"),
    ).filter((element) =>
      element.innerText.toLocaleLowerCase(i18n.language).includes(queryText),
    );
    if (!candidates.length) return;
    const nextIndex =
      searchMatchIndex < 0
        ? direction > 0
          ? 0
          : candidates.length - 1
        : (searchMatchIndex + direction + candidates.length) % candidates.length;
    setSearchMatchIndex(nextIndex);
    candidates[nextIndex].scrollIntoView({
      behavior: window.matchMedia("(prefers-reduced-motion: reduce)").matches
        ? "auto"
        : "smooth",
      block: "center",
    });
  };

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
    img: ({ src, alt }: { src?: string; alt?: string }) => {
      const target = safeImageTarget(src, schoolUrl);
      if (!target) return null;
      return imagesAllowed ? (
        <img src={target} alt={alt ?? ""} loading="lazy" referrerPolicy="no-referrer" />
      ) : (
        <span className="message-image-blocked">
          {t("messages.imagesBlocked")}
        </span>
      );
    },
  };

  return (
    <section
      className={`messages-reader${selectedId !== null ? " has-selection" : ""}${mobileShowingReader ? " mobile-reader-open" : ""}`}
      aria-label={t("nav.messages")}
    >
      <aside className="message-folders-pane" aria-label={t("messages.folders")}>
        <p className="message-pane-heading">{t("messages.folders")}</p>
        {folders.map(({ id, icon: Icon }) => (
          <button
            className="message-folder-button"
            type="button"
            key={id}
            aria-current={folder === id ? "page" : undefined}
            onClick={() => {
              setFolder(id);
              setMobileShowingReader(false);
            }}
          >
            <Icon size={16} aria-hidden="true" />
            <span>{t(id === "starred" ? "messages.starredFolder" : `messages.${id}`)}</span>
          </button>
        ))}
      </aside>

      <section
        className="message-list-pane"
        aria-label={t(folder === "starred" ? "messages.starredFolder" : `messages.${folder}`)}
      >
        <div className="message-list-toolbar">
          <label className="message-search">
            <Search size={15} aria-hidden="true" />
            <span className="visually-hidden">{t("messages.search")}</span>
            <input
              type="search"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              placeholder={t("messages.search")}
              aria-label={t("messages.search")}
            />
          </label>
          <button
            className="icon-button"
            type="button"
            onClick={() => void loadList()}
            aria-label={t("messages.refresh")}
            title={t("messages.refresh")}
            disabled={listLoading}
          >
            <RefreshCw size={16} className={listLoading ? "is-spinning" : ""} />
          </button>
        </div>

        {annotationError ? (
          <p className="message-annotation-error" role="alert">
            {t("messages.annotationsError")}
          </p>
        ) : null}
        {listPartialErrorFolders.length ? (
          <p className="message-list-warning" role="status">
            {t("messages.starredPartial", {
              folders: listPartialErrorFolders
                .map((failedFolder) => t(`messages.${failedFolder}`))
                .join(", "),
            })}
          </p>
        ) : null}
        {listError ? (
          <MessageError
            title={t("messages.listError")}
            retryLabel={t("messages.retry")}
            copyLabel={t("messages.copyDiagnostics")}
            copiedLabel={copyState === "copied" ? t("messages.diagnosticsCopied") : null}
            copyErrorLabel={copyState === "failed" ? t("messages.diagnosticsCopyFailed") : null}
            onRetry={() => void loadList()}
            onCopy={() => void copyDiagnostics()}
          />
        ) : listLoading && messages.length === 0 ? (
          <div className="message-list-loading" role="status">
            <LoaderCircle size={20} className="is-spinning" />
            <span>{t("messages.loading")}</span>
          </div>
        ) : filteredMessages.length === 0 ? (
          <p className="message-list-empty">
            {t(folder === "starred" ? "messages.emptyStarred" : "messages.empty")}
          </p>
        ) : (
          <div
            className="message-list-viewport"
            ref={listViewport}
            onScroll={(event) => setScrollTop(event.currentTarget.scrollTop)}
          >
            <div
              className="message-list-spacer"
              style={{ height: filteredMessages.length * ROW_HEIGHT }}
            >
              {visibleMessages.map((message, offset) => {
                const index = startIndex + offset;
                const isSelected = selectedId === message.Id;
                const annotation =
                  annotations[String(message.Id)] ?? EMPTY_ANNOTATION;
                return (
                  <div
                    className="message-list-entry"
                    key={message.Id}
                    style={{ top: index * ROW_HEIGHT, height: ROW_HEIGHT }}
                  >
                    <button
                      className={`message-list-item${isSelected ? " is-selected" : ""}`}
                      type="button"
                      data-index={index}
                      tabIndex={index === (selectedId === null ? 0 : filteredMessages.findIndex((item) => item.Id === selectedId)) ? 0 : -1}
                      onClick={() => requestOpen(message.Id)}
                      onKeyDown={(event) => {
                        if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
                        event.preventDefault();
                        const nextIndex = Math.min(
                          filteredMessages.length - 1,
                          Math.max(0, index + (event.key === "ArrowDown" ? 1 : -1)),
                        );
                        const viewport = listViewport.current;
                        if (viewport) {
                          viewport.scrollTop = nextIndex * ROW_HEIGHT;
                          window.requestAnimationFrame(() => {
                            viewport
                              .querySelector<HTMLButtonElement>(`[data-index="${nextIndex}"]`)
                              ?.focus();
                          });
                        }
                      }}
                    >
                      <span className="message-row-topline">
                        <span className="message-sender">
                          {!message.Status ? null : (
                            <span className="message-unread-dot" aria-label={t("messages.unread")} />
                          )}
                          {message.Sender || t("messages.noSender")}
                        </span>
                        <time>{formatDate(message.TimeStamp, i18n.language)}</time>
                      </span>
                      <strong>{selectedMessageText(message, t)}</strong>
                      {message.CachedPreview ? (
                        <span className="message-cached-preview">{message.CachedPreview}</span>
                      ) : null}
                      {annotation.labels.length ? (
                        <span
                          className="message-list-labels"
                          title={annotation.labels.join(", ")}
                          aria-label={`${t("messages.labels")}: ${annotation.labels.join(", ")}`}
                        >
                          {annotation.labels.slice(0, 3).map((label) => (
                            <span className="message-label-chip" key={label}>{label}</span>
                          ))}
                          {annotation.labels.length > 3 ? (
                            <span className="message-label-chip">
                              +{annotation.labels.length - 3}
                            </span>
                          ) : null}
                        </span>
                      ) : null}
                    </button>
                    <button
                      className={`message-star-button${annotation.starred ? " is-starred" : ""}`}
                      type="button"
                      aria-label={t(annotation.starred ? "messages.unstarMessage" : "messages.starMessage")}
                      aria-pressed={annotation.starred}
                      title={t(annotation.starred ? "messages.unstarMessage" : "messages.starMessage")}
                      disabled={!annotationsReady}
                      onClick={() => toggleStar(message.Id)}
                    >
                      <Star size={16} fill={annotation.starred ? "currentColor" : "none"} />
                    </button>
                  </div>
                );
              })}
            </div>
          </div>
        )}
      </section>

      <section className="message-reading-pane" aria-label={t("nav.messages")}>
        {mobileShowingReader ? (
          <button
            className="message-back-button"
            type="button"
            onClick={() => setMobileShowingReader(false)}
          >
            <ArrowLeft size={16} aria-hidden="true" />
            {t("messages.backToList")}
          </button>
        ) : null}
        {selectedMessage ? (
          <div className="message-annotations" aria-label={t("messages.labels")}>
            <p className="message-annotations-note">{t("messages.localAnnotations")}</p>
            <div className="message-annotation-controls">
              <button
                className={`message-tool-button${selectedAnnotation.starred ? " is-starred" : ""}`}
                type="button"
                aria-pressed={selectedAnnotation.starred}
                disabled={!annotationsReady}
                onClick={() => toggleStar(selectedMessage.Id)}
              >
                <Star
                  size={15}
                  fill={selectedAnnotation.starred ? "currentColor" : "none"}
                  aria-hidden="true"
                />
                <span>
                  {t(selectedAnnotation.starred ? "messages.starred" : "messages.starMessage")}
                </span>
              </button>
              <form className="message-label-form" onSubmit={addLabel}>
                <label className="visually-hidden" htmlFor="message-label-input">
                  {t("messages.labelPlaceholder")}
                </label>
                <input
                  id="message-label-input"
                  value={labelDraft}
                  onChange={(event) => setLabelDraft(event.target.value)}
                  placeholder={t("messages.labelPlaceholder")}
                  maxLength={40}
                  disabled={!annotationsReady}
                />
                <button
                  className="message-tool-button"
                  type="submit"
                  disabled={!annotationsReady || !labelDraft.trim()}
                >
                  {t("messages.addLabel")}
                </button>
              </form>
            </div>
            {selectedAnnotation.labels.length ? (
              <div className="message-annotation-labels" aria-label={t("messages.labels")}>
                {selectedAnnotation.labels.map((label) => (
                  <span className="message-label-chip" key={label}>
                    {label}
                    <button
                      type="button"
                      aria-label={t("messages.removeLabel", { label })}
                      disabled={!annotationsReady}
                      onClick={() => removeLabel(label)}
                    >
                      ×
                    </button>
                  </span>
                ))}
              </div>
            ) : null}
            {annotationError ? (
              <p className="message-annotation-error" role="alert">
                {t("messages.annotationsError")}
              </p>
            ) : null}
          </div>
        ) : null}
        {!selectedMessage ? (
          <div className="message-reader-placeholder">
            <Mail size={30} aria-hidden="true" />
            <p>{t("messages.selectPrompt")}</p>
          </div>
        ) : contentLoading ? (
          <div className="message-reader-loading" role="status">
            <LoaderCircle size={22} className="is-spinning" />
            <span>{t("messages.loadingBody")}</span>
          </div>
        ) : contentError ? (
          <MessageError
            title={
              diagnosticCause(contentError) === "unsupported printable structure"
                ? t("messages.unknownStructure")
                : t("messages.loadError")
            }
            retryLabel={t("messages.retry")}
            copyLabel={t("messages.copyDiagnostics")}
            copiedLabel={copyState === "copied" ? t("messages.diagnosticsCopied") : null}
            copyErrorLabel={copyState === "failed" ? t("messages.diagnosticsCopyFailed") : null}
            onRetry={() => void openMessage(selectedMessage.Id)}
            onCopy={() => void copyDiagnostics()}
          />
        ) : content ? (
          <article className="message-document">
            <header className="message-document-header">
              <h2>{content.subject || selectedMessageText(selectedMessage, t)}</h2>
              <div className="message-document-tools">
                <label className="message-content-search">
                  <Search size={14} aria-hidden="true" />
                  <input
                    type="search"
                    value={messageSearch}
                    onChange={(event) => {
                      setMessageSearch(event.target.value);
                      setSearchMatchIndex(-1);
                    }}
                    placeholder={t("messages.searchInMessage")}
                    aria-label={t("messages.searchInMessage")}
                  />
                </label>
                {messageSearch ? (
                  <span className="message-search-count" aria-live="polite">
                    {t("messages.matches", { count: searchMatchCount })}
                  </span>
                ) : null}
                <button
                  type="button"
                  className="message-tool-button"
                  onClick={() => void copyMessageText()}
                  title={t("messages.copyText")}
                  aria-label={t("messages.copyText")}
                >
                  <Copy size={15} aria-hidden="true" />
                  <span>{textCopied ? t("messages.copied") : t("messages.copyText")}</span>
                </button>
                <button
                  type="button"
                  className="message-tool-button"
                  onClick={() => window.print()}
                  title={t("messages.printMessage")}
                  aria-label={t("messages.printMessage")}
                >
                  <Printer size={15} aria-hidden="true" />
                  <span>{t("messages.printMessage")}</span>
                </button>
                {searchMatchCount > 0 ? (
                  <div className="message-search-navigation">
                    <button
                      type="button"
                      onClick={() => moveToSearchMatch(-1)}
                      aria-label={t("messages.previousMatch")}
                    >
                      ↑
                    </button>
                    <button
                      type="button"
                      onClick={() => moveToSearchMatch(1)}
                      aria-label={t("messages.nextMatch")}
                    >
                      ↓
                    </button>
                  </div>
                ) : null}
              </div>
              <dl>
                <div>
                  <dt>{t("messages.sender")}</dt>
                  <dd>{content.sender || selectedMessage.Sender || t("messages.noSender")}</dd>
                </div>
                {content.recipients.length ? (
                  <div>
                    <dt>{t("messages.recipients")}</dt>
                    <dd>{content.recipients.join(", ")}</dd>
                  </div>
                ) : null}
                {content.sentAt ? (
                  <div>
                    <dt>{t("messages.sentAt")}</dt>
                    <dd>{content.sentAt}</dd>
                  </div>
                ) : null}
              </dl>
              {hasRemoteImages && !imagesAllowed ? (
                <button
                  type="button"
                  className="secondary-button message-load-images"
                  onClick={() => setImagesAllowed(true)}
                >
                  {t("messages.loadImages")}
                </button>
              ) : null}
            </header>
            <div ref={markdownContent}>
              <div className="message-markdown">
                <ReactMarkdown remarkPlugins={[remarkGfm]} components={markdownComponents}>
                  {content.markdown}
                </ReactMarkdown>
              </div>
              {content.replies.length ? (
                <section className="message-replies" aria-label={t("messages.replies")}>
                  <h3>{t("messages.replies")}</h3>
                  {content.replies.map((reply, index) => (
                    <article className="message-reply" key={`${reply.sentAt}-${index}`}>
                      {reply.subject ? <h4>{reply.subject}</h4> : null}
                      <header>
                        <span>{reply.sender || t("messages.noSender")}</span>
                        {reply.sentAt ? <time>{reply.sentAt}</time> : null}
                      </header>
                      <div className="message-markdown">
                        <ReactMarkdown
                          remarkPlugins={[remarkGfm]}
                          components={markdownComponents}
                        >
                          {reply.markdown}
                        </ReactMarkdown>
                      </div>
                    </article>
                  ))}
                </section>
              ) : null}
            </div>
          </article>
        ) : (
          <div className="message-reader-placeholder">
            <Mail size={30} aria-hidden="true" />
            <p>{t("messages.selectPrompt")}</p>
          </div>
        )}
      </section>

      {pendingId !== null ? (
        <div className="message-dialog-backdrop">
          <section
            className="message-dialog"
            role="dialog"
            aria-modal="true"
            aria-labelledby="message-read-notice-title"
          >
            <p className="eyebrow">{t("nav.messages")}</p>
            <h2 id="message-read-notice-title">{t("messages.readNoticeTitle")}</h2>
            <p>{t("messages.readNoticeBody")}</p>
            {noticePreferenceError ? (
              <p className="message-inline-error" role="alert">
                {t("messages.readNoticePreferenceError")}
              </p>
            ) : null}
            <div className="message-dialog-actions">
              <button
                className="secondary-button"
                type="button"
                onClick={() => setPendingId(null)}
              >
                {t("messages.cancel")}
              </button>
              <button
                className="secondary-button"
                type="button"
                onClick={() => {
                  if (onNeverShowReadNotice()) confirmOpen();
                }}
              >
                {t("messages.neverShowReadNotice")}
              </button>
              <button className="primary-button" type="button" onClick={confirmOpen}>
                {t("messages.continueToMessage")}
              </button>
            </div>
          </section>
        </div>
      ) : null}

      {linkTarget ? (
        <div className="message-dialog-backdrop">
          <section
            className="message-dialog"
            role="dialog"
            aria-modal="true"
            aria-labelledby="message-link-confirm-title"
          >
            <p className="eyebrow">{t("messages.openLink")}</p>
            <h2 id="message-link-confirm-title">{t("messages.linkConfirmTitle")}</h2>
            <p>{t("messages.linkConfirmBody")}</p>
            <code className="message-link-destination">{linkTarget}</code>
            {linkError ? <p className="message-inline-error" role="alert">{t("messages.linkOpenFailed")}</p> : null}
            <div className="message-dialog-actions">
              <button
                className="secondary-button"
                type="button"
                onClick={() => setLinkTarget(null)}
              >
                {t("messages.cancel")}
              </button>
              <button className="primary-button" type="button" onClick={() => void confirmExternalLink()}>
                {t("messages.confirmOpen")}
              </button>
            </div>
          </section>
        </div>
      ) : null}
    </section>
  );
}

function MessageError({
  title,
  retryLabel,
  copyLabel,
  copiedLabel,
  copyErrorLabel,
  onRetry,
  onCopy,
}: {
  title: string;
  retryLabel: string;
  copyLabel: string;
  copiedLabel: string | null;
  copyErrorLabel: string | null;
  onRetry: () => void;
  onCopy: () => void;
}) {
  return (
    <div className="message-error-state" role="alert">
      <p>{title}</p>
      <div className="message-error-actions">
        <button className="primary-button" type="button" onClick={onRetry}>
          {retryLabel}
        </button>
        <button className="secondary-button" type="button" onClick={onCopy}>
          {copyLabel}
        </button>
      </div>
      {copiedLabel ? <span role="status">{copiedLabel}</span> : null}
      {copyErrorLabel ? <span className="message-inline-error">{copyErrorLabel}</span> : null}
    </div>
  );
}
