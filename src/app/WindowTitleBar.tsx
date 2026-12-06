import { useEffect, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Copy, Minus, Square, X } from "lucide-react";
import { useTranslation } from "react-i18next";

const resizeHandles = [
  ["NorthWest", "window-resize-northwest"],
  ["North", "window-resize-north"],
  ["NorthEast", "window-resize-northeast"],
  ["West", "window-resize-west"],
  ["East", "window-resize-east"],
  ["SouthWest", "window-resize-southwest"],
  ["South", "window-resize-south"],
  ["SouthEast", "window-resize-southeast"],
] as const;

export function WindowTitleBar() {
  const { t } = useTranslation();
  const [maximized, setMaximized] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    if (!isTauri()) return;

    let active = true;
    let unlisten: (() => void) | undefined;
    const window = getCurrentWindow();
    const syncMaximized = async () => {
      try {
        const nextMaximized = await window.isMaximized();
        if (active) setMaximized(nextMaximized);
      } catch {
        if (active) setError(t("windowControlError"));
      }
    };

    void syncMaximized();
    void window
      .onResized(() => void syncMaximized())
      .then((stopListening) => {
        if (active) unlisten = stopListening;
        else stopListening();
      })
      .catch(() => {
        if (active) setError(t("windowControlError"));
      });

    return () => {
      active = false;
      unlisten?.();
    };
  }, [t]);

  if (!isTauri()) return null;

  const runWindowAction = async (action: () => Promise<void>) => {
    setError("");
    try {
      await action();
    } catch {
      setError(t("windowControlError"));
    }
  };

  const toggleMaximize = async () => {
    await runWindowAction(async () => {
      const window = getCurrentWindow();
      await window.toggleMaximize();
      setMaximized(await window.isMaximized());
    });
  };

  return (
    <div
      className="window-titlebar"
      onDoubleClick={(event) => {
        if (
          !(event.target instanceof Element && event.target.closest("button"))
        ) {
          void toggleMaximize();
        }
      }}
    >
      <span data-tauri-drag-region="" className="window-titlebar-name">{t("appName")}</span>
      {error ? <span data-tauri-drag-region="" className="window-control-error" role="alert">{error}</span> : null}
      <div data-tauri-drag-region="" className="window-titlebar-drag-space" />
      <div className="window-controls">
        <button
          type="button"
          aria-label={t("windowMinimize")}
          title={t("windowMinimize")}
          onClick={() => void runWindowAction(() => getCurrentWindow().minimize())}
        >
          <Minus size={15} aria-hidden="true" />
        </button>
        <button
          type="button"
          aria-label={t(maximized ? "windowRestore" : "windowMaximize")}
          title={t(maximized ? "windowRestore" : "windowMaximize")}
          onClick={() => void toggleMaximize()}
        >
          {maximized ? (
            <Copy size={13} aria-hidden="true" />
          ) : (
            <Square size={13} aria-hidden="true" />
          )}
        </button>
        <button
          className="window-close"
          type="button"
          aria-label={t("windowClose")}
          title={t("windowClose")}
          onClick={() => void runWindowAction(() => getCurrentWindow().close())}
        >
          <X size={16} aria-hidden="true" />
        </button>
      </div>
      <div className="window-resize-handles" aria-hidden="true">
        {resizeHandles.map(([direction, className]) => (
          <div
            className={className}
            key={direction}
            onMouseDown={(event) => {
              event.preventDefault();
              event.stopPropagation();
              void runWindowAction(() =>
                getCurrentWindow().startResizeDragging(direction),
              );
            }}
          />
        ))}
      </div>
    </div>
  );
}
