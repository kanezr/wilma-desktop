pub(crate) fn initialization_script() -> Option<&'static str> {
    Some(
        r#"
(() => {
  // The bridge only runs in a top-level Wilma page and polls message lists only.
  if (window.top !== window || location.protocol !== "https:" ||
      !location.hostname.toLowerCase().endsWith(".inschool.fi")) return;

  const tauri = window.__TAURI_INTERNALS__;
  if (!tauri || typeof tauri.invoke !== "function") return;

  const invoke = tauri.invoke.bind(tauri);
  let captureEnabled = false;
  let messagesViewActive = null;
  const reportMessagesViewState = () => {
    const active = location.pathname.replace(/\/+$/, "") === "/messages";
    if (active === messagesViewActive) return;
    messagesViewActive = active;
    invoke("report_messages_view_state", { active })
      .catch((error) => console.error("Wilma Desktop message-view status failed:", String(error)));
  };
  const wrapHistoryMethod = (method) => {
    const original = history[method];
    history[method] = function() {
      const result = original.apply(this, arguments);
      setTimeout(reportMessagesViewState, 0);
      return result;
    };
  };
  wrapHistoryMethod("pushState");
  wrapHistoryMethod("replaceState");
  window.addEventListener("popstate", reportMessagesViewState);
  reportMessagesViewState();

  const messageListUrl = (url) => {
    let parsedUrl;
    try {
      parsedUrl = new URL(url, location.href);
    } catch {
      return null;
    }
    return parsedUrl.origin === location.origin && parsedUrl.pathname === "/messages/list"
      ? parsedUrl
      : null;
  };
  const applyCaptureEnabled = (enabled) => {
    captureEnabled = enabled === true;
    if (captureEnabled) {
      reportObservedRequest(location.href, "DOCUMENT", document.contentType, 0, true);
    }
  };
  const setCaptureEnabled = (enabled) => {
    applyCaptureEnabled(enabled);
    if (captureEnabled) {
      invoke("get_debug_capture_enabled")
        .catch((error) => console.error("Wilma Desktop capture bridge unavailable:", String(error)));
    }
  };
  Object.defineProperty(window, "__WILMA_DESKTOP_SET_CAPTURE_ENABLED__", {
    value: setCaptureEnabled,
    configurable: true
  });

  // Read the persisted developer-only setting; this does not make an HTTP request.
  invoke("get_debug_capture_enabled")
    .then(applyCaptureEnabled)
    .catch((error) => console.error("Wilma Desktop capture setting unavailable:", String(error)));

  const observedPaths = new Set();
  const reportObservedRequest = (url, method, contentType, status, isDocument = false) => {
    if (!captureEnabled) return;
    let parsedUrl;
    try {
      parsedUrl = new URL(url, location.href);
    } catch {
      return;
    }
    if (parsedUrl.origin !== location.origin) return;
    const requestMethod = String(method).toUpperCase();
    if (!isDocument &&
        !["GET", "POST", "PUT", "PATCH", "DELETE", "OPTIONS", "HEAD"].includes(requestMethod)) return;
    if (!isDocument && (status < 100 || status >= 600)) return;

    const path = parsedUrl.pathname;
    const observationKey = `${requestMethod}|${path}|${contentType}`;
    if (observedPaths.has(observationKey)) return;
    observedPaths.add(observationKey);
    invoke("report_debug_capture_observation", {
      path,
      method: isDocument ? "DOCUMENT" : requestMethod,
      status,
      contentType: String(contentType || "")
    })
      .catch((error) => console.error("Wilma Desktop request diagnostics failed:", String(error)));
  };

  const candidateUrl = (url) => {
    let parsedUrl;
    try {
      parsedUrl = new URL(url, location.href);
    } catch {
      return null;
    }
    if (parsedUrl.origin !== location.origin) return null;

    const segments = parsedUrl.pathname.split("/").filter(Boolean);
    if (segments.some((segment) => segment.toLowerCase() === "token")) return null;
    const isKnownMessageList = messageListUrl(parsedUrl.href) !== null;
    const hasIndexJson = `${parsedUrl.pathname}${parsedUrl.search}`.toLowerCase().includes("index_json");
    if (!isKnownMessageList && !hasIndexJson) return null;

    // Never capture individual message routes; only list routes are eligible.
    const messagesIndex = segments.findIndex((segment) =>
      ["message", "messages"].includes(segment.toLowerCase())
    );
    if (messagesIndex >= 0 &&
        !isKnownMessageList &&
        messagesIndex + 1 < segments.length &&
        (messagesIndex + 2 !== segments.length ||
         !segments[messagesIndex + 1].toLowerCase().includes("index_json"))) return null;
    return parsedUrl;
  };

  const shouldCapture = (url, method, contentType, status, body) => {
    if (!captureEnabled || String(method).toUpperCase() !== "GET" ||
        status < 200 || status >= 300 ||
        typeof body !== "string" || body.length > 2 * 1024 * 1024) return;
    const parsedUrl = candidateUrl(url);
    if (!parsedUrl) return;
    try {
      JSON.parse(body);
    } catch {
      return;
    }

    const captureUrl = new URL(parsedUrl.origin + parsedUrl.pathname);
    if (String(method).toUpperCase() === "GET" &&
        !parsedUrl.pathname.toLowerCase().includes("index_json") &&
        parsedUrl.search.toLowerCase().includes("index_json")) {
      captureUrl.search = "?format=index_json";
    }
    invoke("capture_index_json", {
      requestUrl: captureUrl.href,
      method: "GET",
      contentType: String(contentType || ""),
      status,
      body
    }).catch((error) => console.error("Wilma Desktop JSON capture failed:", String(error)));
  };

  const cacheMessageList = (url, method, status, body) => {
    const parsedUrl = messageListUrl(url);
    if (!parsedUrl || String(method).toUpperCase() !== "GET" ||
        status < 200 || status >= 300 || typeof body !== "string") return;
    if (new TextEncoder().encode(body).length > 2 * 1024 * 1024) {
      console.warn("Wilma Desktop message cache skipped a response larger than 2 MiB.");
      return;
    }
    invoke("cache_wilma_message_list", {
      path: parsedUrl.pathname,
      method: "GET",
      status,
      body
    }).catch((error) => console.error("Wilma Desktop message cache failed:", String(error)));
  };

  const processResponseBody = (url, method, contentType, status, body) => {
    cacheMessageList(url, method, status, body);
    if (captureEnabled) shouldCapture(url, method, contentType, status, body);
  };

  const originalFetch = window.fetch;
  let messagePollInFlight = false;

  const pollMessages = async (pollId) => {
    let resultReported = false;
    const reportResult = (outcome) => {
      if (resultReported) return Promise.resolve();
      resultReported = true;
      return invoke("report_message_poll_result", { pollId, outcome })
        .catch((error) => console.error("Wilma Desktop poll status failed:", String(error)));
    };

    if (messagePollInFlight) {
      await reportResult("error");
      return;
    }
    if (!navigator.onLine) {
      await reportResult("offline");
      return;
    }

    messagePollInFlight = true;
    const controller = new AbortController();
    const timeout = setTimeout(() => controller.abort(), 25000);
    try {
      const requestUrl = new URL("/messages/list", location.origin);
      const response = await originalFetch.call(window, requestUrl.href, {
        method: "GET",
        credentials: "include",
        cache: "no-store",
        signal: controller.signal
      });
      const responseUrl = response.url || requestUrl.href;
      const contentType = response.headers.get("content-type");
      reportObservedRequest(responseUrl, "GET", contentType, response.status);

      if (response.status === 401 ||
          (response.redirected && !messageListUrl(responseUrl)) ||
          String(contentType || "").toLowerCase().includes("text/html")) {
        await reportResult("session_expired");
        return;
      }
      if (!response.ok) {
        await reportResult("error");
        return;
      }

      const body = await response.text();
      if (new TextEncoder().encode(body).length > 2 * 1024 * 1024) {
        await reportResult("error");
        return;
      }
      await invoke("cache_wilma_message_list", {
        path: "/messages/list",
        method: "GET",
        status: response.status,
        body
      });
      if (captureEnabled) shouldCapture(responseUrl, "GET", contentType, response.status, body);
      await reportResult("success");
    } catch (error) {
      console.error("Wilma Desktop message poll failed:", String(error));
      await reportResult(navigator.onLine ? "error" : "offline");
    } finally {
      clearTimeout(timeout);
      messagePollInFlight = false;
    }
  };
  Object.defineProperty(window, "__WILMA_DESKTOP_POLL_MESSAGES__", {
    value: pollMessages,
    configurable: true
  });

  window.fetch = function(input, init) {
    let requestUrl;
    let method;
    try {
      const request = input instanceof Request ? input : null;
      requestUrl = request ? request.url : String(input);
      method = (init && init.method) || (request && request.method) || "GET";
    } catch {
      return originalFetch.apply(this, arguments);
    }

    const result = originalFetch.apply(this, arguments);
    return result.then((response) => {
      const responseUrl = response.url || requestUrl;
      const contentType = response.headers.get("content-type");
      reportObservedRequest(responseUrl, method, contentType, response.status);
      const isGet = String(method).toUpperCase() === "GET";
      const isMessageList = messageListUrl(responseUrl) !== null;
      const isDebugCaptureCandidate = captureEnabled && candidateUrl(responseUrl);
      if (isGet && (isMessageList || isDebugCaptureCandidate)) {
        try {
          const clone = response.clone();
          clone.text().then((body) => {
            processResponseBody(responseUrl, method, contentType, response.status, body);
          }).catch((error) => console.error("Wilma Desktop response read failed:", String(error)));
        } catch (error) {
          console.error("Wilma Desktop response clone failed:", String(error));
        }
      }
      return response;
    });
  };

  const xhr = window.XMLHttpRequest;
  const originalOpen = xhr.prototype.open;
  const originalSend = xhr.prototype.send;
  const xhrRequests = new WeakMap();
  xhr.prototype.open = function(method, url) {
    xhrRequests.set(this, { method, url: String(url) });
    return originalOpen.apply(this, arguments);
  };
  xhr.prototype.send = function() {
    const request = xhrRequests.get(this);
    if (request) {
      this.addEventListener("load", () => {
        const responseUrl = this.responseURL || request.url;
        const contentType = this.getResponseHeader("content-type");
        reportObservedRequest(
          responseUrl,
          request.method,
          contentType,
          this.status
        );
        const isGet = String(request.method).toUpperCase() === "GET";
        const isMessageList = messageListUrl(responseUrl) !== null;
        const isDebugCaptureCandidate = captureEnabled && candidateUrl(responseUrl);
        if (!isGet || (!isMessageList && !isDebugCaptureCandidate)) return;
        let body;
        try {
          if (this.responseType === "json") {
            body = JSON.stringify(this.response);
            if (typeof body !== "string") return;
          } else if (this.responseType === "" || this.responseType === "text") {
            body = this.responseText;
          } else {
            return;
          }
          processResponseBody(responseUrl,
            request.method,
            contentType, this.status, body);
        } catch (error) {
          console.error("Wilma Desktop XHR capture failed:", String(error));
        }
      }, { once: true });
    }
    return originalSend.apply(this, arguments);
  };
})();
"#,
    )
}
