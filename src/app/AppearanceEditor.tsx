import { useState, type DragEvent } from "react";
import {
  ArrowDown,
  ArrowUp,
  Copy,
  Download,
  ImagePlus,
  Plus,
  RotateCcw,
  Trash2,
  Upload,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { useAppearanceStore } from "../theme/appearanceStore";
import type {
  AppearanceColorOverrides,
  AppearanceLibrary,
  AppearanceSettings,
} from "../lib/tauri";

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

const colorFields: {
  key: keyof AppearanceColorOverrides;
  token: string;
}[] = [
  { key: "page", token: "page" },
  { key: "surface", token: "surface" },
  { key: "surfaceRaised", token: "surfaceRaised" },
  { key: "text", token: "text" },
  { key: "textMuted", token: "textMuted" },
  { key: "border", token: "border" },
  { key: "topbar", token: "topbar" },
  { key: "topbarText", token: "topbarText" },
];

function moveTheme(library: AppearanceLibrary, fromId: string, toId: string) {
  const themes = [...library.themes];
  const from = themes.findIndex((theme) => theme.id === fromId);
  const to = themes.findIndex((theme) => theme.id === toId);
  if (from < 0 || to < 0 || from === to) return library;
  const [theme] = themes.splice(from, 1);
  themes.splice(to, 0, theme);
  return { ...library, themes };
}

export function AppearanceEditor() {
  const { t } = useTranslation();
  const settings = useAppearanceStore((state) => state.settings);
  const library = useAppearanceStore((state) => state.library);
  const loading = useAppearanceStore((state) => state.loading);
  const error = useAppearanceStore((state) => state.error);
  const backgroundDataUrl = useAppearanceStore((state) => state.backgroundDataUrl);
  const backgroundError = useAppearanceStore((state) => state.backgroundError);
  const updateSettings = useAppearanceStore((state) => state.updateSettings);
  const updateLibrary = useAppearanceStore((state) => state.updateLibrary);
  const importImage = useAppearanceStore((state) => state.importImage);
  const removeImage = useAppearanceStore((state) => state.removeImage);
  const exportTheme = useAppearanceStore((state) => state.exportTheme);
  const importTheme = useAppearanceStore((state) => state.importTheme);
  const clearError = useAppearanceStore((state) => state.clearError);
  const load = useAppearanceStore((state) => state.load);
  const accountId = useAppearanceStore((state) => state.accountId);
  const [includeImage, setIncludeImage] = useState(false);

  if (loading || !settings || !library) {
    return (
      <section className="appearance-panel" aria-busy="true">
        <div className="skeleton appearance-skeleton" />
        <div className="skeleton appearance-skeleton" />
        <div className="skeleton appearance-skeleton" />
      </section>
    );
  }

  const activeTheme = library.themes.find(
    (theme) => theme.id === library.activeThemeId,
  );
  const update = (patch: Partial<AppearanceSettings>) =>
    updateSettings({ ...settings, ...patch });

  const createTheme = () => {
    if (library.themes.length >= 25 || !activeTheme) return;
    const id = crypto.randomUUID();
    void updateLibrary({
      activeThemeId: id,
      themes: [
        ...library.themes,
        {
          id,
          name: t("appearance.newTheme", { count: library.themes.length + 1 }),
          builtIn: false,
          settings: activeTheme.settings,
        },
      ],
    });
  };

  const duplicateTheme = () => {
    if (library.themes.length >= 25 || !activeTheme) return;
    const id = crypto.randomUUID();
    void updateLibrary({
      activeThemeId: id,
      themes: [
        ...library.themes,
        {
          id,
          name: t("appearance.themeCopy", { name: activeTheme.name }),
          builtIn: false,
          settings: activeTheme.settings,
        },
      ],
    });
  };

  const deleteTheme = () => {
    if (!activeTheme || activeTheme.builtIn) return;
    const themes = library.themes.filter((theme) => theme.id !== activeTheme.id);
    void updateLibrary({
      activeThemeId: "builtin-light",
      themes,
    });
  };

  const saveThemeName = (name: string) => {
    if (!activeTheme || activeTheme.builtIn) return;
    const trimmed = name.trim();
    if (!trimmed) return;
    void updateLibrary({
      ...library,
      themes: library.themes.map((theme) =>
        theme.id === activeTheme.id ? { ...theme, name: trimmed.slice(0, 48) } : theme,
      ),
    });
  };

  const reorderTile = (id: string, offset: number) => {
    const index = settings.tiles.findIndex((tile) => tile.id === id);
    const nextIndex = index + offset;
    if (index < 0 || nextIndex < 0 || nextIndex >= settings.tiles.length) return;
    const tiles = [...settings.tiles];
    [tiles[index], tiles[nextIndex]] = [tiles[nextIndex], tiles[index]];
    update({ tiles });
  };

  const contrastChecks = [
    {
      label: t("appearance.colors.text"),
      ratio: contrastRatio(
        settings.colors.text ?? defaultColor("text", settings.theme),
        settings.colors.surface ?? defaultColor("surface", settings.theme),
      ),
    },
    {
      label: t("appearance.colors.textMuted"),
      ratio: contrastRatio(
        settings.colors.textMuted ?? defaultColor("textMuted", settings.theme),
        settings.colors.surface ?? defaultColor("surface", settings.theme),
      ),
    },
    {
      label: t("appearance.colors.topbarText"),
      ratio: contrastRatio(
        settings.colors.topbarText ?? defaultColor("topbarText", settings.theme),
        settings.colors.topbar ?? defaultColor("topbar", settings.theme),
      ),
    },
  ];
  const contrastFailures = contrastChecks.filter((check) => check.ratio < 4.5);

  const onTileDrop = (event: DragEvent<HTMLDivElement>, targetId: string) => {
    event.preventDefault();
    const sourceId = event.dataTransfer.getData("text/plain");
    const sourceIndex = settings.tiles.findIndex((tile) => tile.id === sourceId);
    const targetIndex = settings.tiles.findIndex((tile) => tile.id === targetId);
    if (sourceIndex < 0 || targetIndex < 0) return;
    const tiles = [...settings.tiles];
    const [dragged] = tiles.splice(sourceIndex, 1);
    tiles.splice(targetIndex, 0, dragged);
    update({ tiles });
  };

  return (
    <div className="appearance-panel">
      {error ? (
        <div className="appearance-error" role="alert">
          <span>{error}</span>
          <button type="button" className="text-button" onClick={clearError}>
            {t("dismiss")}
          </button>
        </div>
      ) : null}
      {backgroundError ? (
        <div className="appearance-error" role="status">{backgroundError}</div>
      ) : null}

      <section className="appearance-section theme-library-section">
        <div className="section-title-row">
          <div>
            <p className="eyebrow">{t("appearance.themeCollection")}</p>
            <h2>{t("appearance.themeSlots", { count: library.themes.length })}</h2>
            <p className="section-description">{t("appearance.themeSlotsHelp")}</p>
          </div>
          <button
            type="button"
            className="secondary-button"
            onClick={createTheme}
            disabled={library.themes.length >= 25}
          >
            <Plus size={16} aria-hidden="true" />
            {t("appearance.newThemeButton")}
          </button>
        </div>

        <div className="theme-slot-grid" aria-label={t("appearance.themeCollection")}>
          {library.themes.map((theme, index) => (
            <button
              type="button"
              key={theme.id}
              className={`theme-slot ${theme.id === library.activeThemeId ? "is-active" : ""}`}
              onClick={() =>
                void updateLibrary({ ...library, activeThemeId: theme.id })
              }
              aria-pressed={theme.id === library.activeThemeId}
              title={theme.name}
            >
              <span
                className="theme-slot-swatch"
                style={{
                  background:
                    theme.settings.background.preset === "none"
                      ? theme.settings.accent
                      : `linear-gradient(135deg, ${theme.settings.accent}, var(--surface))`,
                }}
              />
              <span className="theme-slot-label">{theme.name}</span>
              <span className="theme-slot-number">{index + 1}</span>
            </button>
          ))}
          {Array.from({ length: 25 - library.themes.length }, (_, index) => (
            <button
              type="button"
              className="theme-slot theme-slot-empty"
              key={`empty-${index}`}
              onClick={createTheme}
              disabled={library.themes.length >= 25}
              aria-label={t("appearance.emptyThemeSlot", {
                count: library.themes.length + index + 1,
              })}
            >
              <Plus size={17} aria-hidden="true" />
              <span>{library.themes.length + index + 1}</span>
            </button>
          ))}
        </div>

        {activeTheme ? (
          <div className="theme-slot-actions">
            {activeTheme.builtIn ? (
              <strong>{activeTheme.name}</strong>
            ) : (
              <label className="field-control theme-name-control">
                <span>{t("appearance.themeName")}</span>
                <input
                  key={activeTheme.id}
                  defaultValue={activeTheme.name}
                  maxLength={48}
                  onBlur={(event) => saveThemeName(event.currentTarget.value)}
                  onKeyDown={(event) => {
                    if (event.key === "Enter") event.currentTarget.blur();
                  }}
                />
              </label>
            )}
            <div className="inline-actions">
              <button
                type="button"
                className="secondary-button"
                onClick={duplicateTheme}
                disabled={library.themes.length >= 25}
              >
                <Copy size={15} aria-hidden="true" />
                {t("appearance.duplicate")}
              </button>
              {!activeTheme.builtIn ? (
                <button
                  type="button"
                  className="secondary-button danger-button"
                  onClick={deleteTheme}
                >
                  <Trash2 size={15} aria-hidden="true" />
                  {t("appearance.delete")}
                </button>
              ) : null}
            </div>
          </div>
        ) : null}
      </section>

      <section className="appearance-section">
        <div className="section-title-row">
          <div>
            <p className="eyebrow">{t("appearance.livePreview")}</p>
            <h2>{t("appearance.designTitle")}</h2>
          </div>
          <div className="preview-chip">{t("appearance.previewApplied")}</div>
        </div>
        <div className="appearance-preview">
          <div className="preview-mini-tile">
            <span className="preview-dot" />
            <div>
              <strong>{t("appearance.previewCardTitle")}</strong>
              <p>{t("appearance.previewCardText")}</p>
            </div>
            <span className="preview-number">03</span>
          </div>
          <div className="preview-mini-tile preview-mini-tile-muted">
            <span className="preview-bar" />
            <span className="preview-bar short" />
          </div>
        </div>

        <div className="editor-grid">
          <label className="field-control">
            <span>{t("theme")}</span>
            <select
              value={settings.theme}
              onChange={(event) =>
                update({ theme: event.target.value as AppearanceSettings["theme"] })
              }
            >
              <option value="system">{t("system")}</option>
              <option value="light">{t("light")}</option>
              <option value="dark">{t("dark")}</option>
            </select>
          </label>
          <label className="field-control">
            <span>{t("appearance.accent")}</span>
            <input
              type="color"
              value={settings.accent}
              onChange={(event) => update({ accent: event.target.value })}
            />
          </label>
          <label className="field-control">
            <span>{t("appearance.fontSize")}</span>
            <select
              value={settings.fontSize}
              onChange={(event) =>
                update({ fontSize: event.target.value as AppearanceSettings["fontSize"] })
              }
            >
              {(["small", "medium", "large"] as const).map((value) => (
                <option key={value} value={value}>{t(`appearance.${value}`)}</option>
              ))}
            </select>
          </label>
          <label className="field-control">
            <span>{t("appearance.density")}</span>
            <select
              value={settings.density}
              onChange={(event) =>
                update({ density: event.target.value as AppearanceSettings["density"] })
              }
            >
              {(["compact", "comfortable", "large"] as const).map((value) => (
                <option key={value} value={value}>{t(`appearance.${value}`)}</option>
              ))}
            </select>
          </label>
          <label className="field-control">
            <span>{t("appearance.surfaceStyle")}</span>
            <select
              value={settings.surface}
              onChange={(event) =>
                update({ surface: event.target.value as AppearanceSettings["surface"] })
              }
            >
              <option value="glass">{t("appearance.glass")}</option>
              <option value="solid">{t("appearance.solid")}</option>
            </select>
          </label>
          <label className="field-control range-control">
            <span>{t("appearance.roundness", { value: settings.cornerRadius })}</span>
            <input
              type="range"
              min="8"
              max="36"
              value={settings.cornerRadius}
              onChange={(event) => update({ cornerRadius: Number(event.target.value) })}
            />
          </label>
          <label className="field-control range-control">
            <span>{t("appearance.tileOpacity", { value: settings.tileOpacity })}</span>
            <input
              type="range"
              min="78"
              max="100"
              value={settings.tileOpacity}
              onChange={(event) => update({ tileOpacity: Number(event.target.value) })}
            />
          </label>
        </div>

        <div className="color-editor">
          <h3>{t("appearance.colorsTitle")}</h3>
          <div className="color-grid">
            {colorFields.map(({ key, token }) => (
              <label className="color-field" key={key}>
                <span>{t(`appearance.colors.${token}`)}</span>
                <input
                  type="color"
                  value={settings.colors[key] ?? defaultColor(token, settings.theme)}
                  onChange={(event) =>
                    update({
                      colors: { ...settings.colors, [key]: event.target.value },
                    })
                  }
                />
                <button
                  type="button"
                  className="text-button"
                  onClick={() =>
                    update({
                      colors: { ...settings.colors, [key]: null },
                    })
                  }
                  aria-label={t("appearance.resetColor", {
                    color: t(`appearance.colors.${token}`),
                  })}
                >
                  {t("appearance.reset")}
                </button>
              </label>
            ))}
          </div>
          <div
            className={`contrast-report ${contrastFailures.length ? "has-warning" : ""}`}
            role="status"
          >
            <span>
              {contrastChecks
                .map((check) => `${check.label}: ${check.ratio.toFixed(1)}:1`)
                .join(" · ")}
            </span>
            <strong>
              {contrastFailures.length
                ? t("appearance.contrastWarning", {
                    labels: contrastFailures.map((check) => check.label).join(", "),
                  })
                : t("appearance.contrastPass")}
            </strong>
          </div>
        </div>
      </section>

      <section className="appearance-section">
        <p className="eyebrow">{t("appearance.background")}</p>
        <h2>{t("appearance.backgroundTitle")}</h2>
        <div className="editor-grid">
          <label className="field-control">
            <span>{t("appearance.backgroundStyle")}</span>
            <select
              value={settings.background.preset}
              onChange={(event) =>
                update({
                  background: {
                    ...settings.background,
                    preset: event.target.value as AppearanceSettings["background"]["preset"],
                    imageId:
                      event.target.value === "image"
                        ? settings.background.imageId
                        : settings.background.imageId,
                  },
                })
              }
            >
              {(
                ["none", "aurora", "sunset", "meadow", "ocean", "cream", "slate", "image"] as const
              ).map((value) => (
                <option key={value} value={value}>{t(`appearance.backgrounds.${value}`)}</option>
              ))}
            </select>
          </label>
          <label className="field-control">
            <span>{t("appearance.fit")}</span>
            <select
              value={settings.background.fit}
              onChange={(event) =>
                update({
                  background: {
                    ...settings.background,
                    fit: event.target.value as AppearanceSettings["background"]["fit"],
                  },
                })
              }
            >
              {(["cover", "contain", "tile"] as const).map((value) => (
                <option key={value} value={value}>{t(`appearance.fitModes.${value}`)}</option>
              ))}
            </select>
          </label>
          <label className="field-control">
            <span>{t("appearance.tint")}</span>
            <input
              type="color"
              value={settings.background.tint}
              onChange={(event) =>
                update({
                  background: { ...settings.background, tint: event.target.value },
                })
              }
            />
          </label>
          <RangeField
            label={t("appearance.blur", { value: settings.background.blur })}
            min={0}
            max={24}
            value={settings.background.blur}
            onChange={(value) =>
              update({ background: { ...settings.background, blur: value } })
            }
          />
          <RangeField
            label={t("appearance.dim", { value: settings.background.dim })}
            min={0}
            max={60}
            value={settings.background.dim}
            onChange={(value) =>
              update({ background: { ...settings.background, dim: value } })
            }
          />
          <RangeField
            label={t("appearance.tintOpacity", { value: settings.background.tintOpacity })}
            min={0}
            max={60}
            value={settings.background.tintOpacity}
            onChange={(value) =>
              update({ background: { ...settings.background, tintOpacity: value } })
            }
          />
        </div>
        <div className="inline-actions background-actions">
          <button type="button" className="secondary-button" onClick={() => void importImage()}>
            <ImagePlus size={16} aria-hidden="true" />
            {t("appearance.chooseImage")}
          </button>
          <button
            type="button"
            className="secondary-button"
            onClick={() => void removeImage()}
            disabled={!settings.background.imageId && !backgroundDataUrl}
          >
            <Trash2 size={15} aria-hidden="true" />
            {t("appearance.removeImage")}
          </button>
          {backgroundDataUrl ? (
            <span className="local-image-note">{t("appearance.imageStoredLocally")}</span>
          ) : null}
        </div>
      </section>

      <section className="appearance-section">
        <div className="section-title-row">
          <div>
            <p className="eyebrow">{t("appearance.homeLayout")}</p>
            <h2>{t("appearance.layoutTitle")}</h2>
          </div>
          <button
            type="button"
            className="secondary-button"
            onClick={() =>
              update({
                tiles: defaultTiles.map((id) => ({
                  id,
                  visible: true,
                  size: "medium",
                })),
              })
            }
          >
            <RotateCcw size={15} aria-hidden="true" />
            {t("appearance.resetLayout")}
          </button>
        </div>
        <p className="section-description">{t("appearance.dragTilesHelp")}</p>
        <div className="tile-layout-list">
          {settings.tiles.map((tile, index) => (
            <div
              className="tile-layout-row"
              key={tile.id}
              draggable
              onDragStart={(event) => event.dataTransfer.setData("text/plain", tile.id)}
              onDragOver={(event) => event.preventDefault()}
              onDrop={(event) => onTileDrop(event, tile.id)}
            >
              <span className="drag-grip" aria-hidden="true">⠿</span>
              <label className="tile-visible-toggle">
                <input
                  type="checkbox"
                  checked={tile.visible}
                  onChange={(event) =>
                    update({
                      tiles: settings.tiles.map((item) =>
                        item.id === tile.id ? { ...item, visible: event.target.checked } : item,
                      ),
                    })
                  }
                />
                <span>{t(`nav.${tile.id}`)}</span>
              </label>
              <select
                value={tile.size}
                onChange={(event) =>
                  update({
                    tiles: settings.tiles.map((item) =>
                      item.id === tile.id
                        ? { ...item, size: event.target.value as typeof item.size }
                        : item,
                    ),
                  })
                }
                aria-label={t("appearance.tileSize", { title: t(`nav.${tile.id}`) })}
              >
                {(["small", "medium", "large"] as const).map((size) => (
                  <option key={size} value={size}>{t(`appearance.${size}`)}</option>
                ))}
              </select>
              <div className="tile-order-buttons">
                <button
                  type="button"
                  className="icon-button"
                  onClick={() => reorderTile(tile.id, -1)}
                  disabled={index === 0}
                  aria-label={t("appearance.moveUp")}
                >
                  <ArrowUp size={15} aria-hidden="true" />
                </button>
                <button
                  type="button"
                  className="icon-button"
                  onClick={() => reorderTile(tile.id, 1)}
                  disabled={index === settings.tiles.length - 1}
                  aria-label={t("appearance.moveDown")}
                >
                  <ArrowDown size={15} aria-hidden="true" />
                </button>
              </div>
            </div>
          ))}
        </div>
      </section>

      <section className="appearance-section import-export-section">
        <div>
          <p className="eyebrow">{t("appearance.portability")}</p>
          <h2>{t("appearance.importExportTitle")}</h2>
          <p className="section-description">{t("appearance.importExportHelp")}</p>
        </div>
        <label className="checkbox-control">
          <input
            type="checkbox"
            checked={includeImage}
            onChange={(event) => setIncludeImage(event.target.checked)}
          />
          <span>{t("appearance.includeImage")}</span>
        </label>
        <div className="inline-actions">
          <button
            type="button"
            className="secondary-button"
            onClick={() => void exportTheme(includeImage)}
          >
            <Download size={15} aria-hidden="true" />
            {t("appearance.exportTheme")}
          </button>
          <button
            type="button"
            className="secondary-button"
            onClick={() => void importTheme(includeImage)}
          >
            <Upload size={15} aria-hidden="true" />
            {t("appearance.importTheme")}
          </button>
          {accountId ? <span className="local-image-note">{t("appearance.accountScoped")}</span> : null}
        </div>
      </section>
    </div>
  );
}

function RangeField({
  label,
  min,
  max,
  value,
  onChange,
}: {
  label: string;
  min: number;
  max: number;
  value: number;
  onChange: (value: number) => void;
}) {
  return (
    <label className="field-control range-control">
      <span>{label}</span>
      <input
        type="range"
        min={min}
        max={max}
        value={value}
        onChange={(event) => onChange(Number(event.target.value))}
      />
    </label>
  );
}

function defaultColor(token: string, theme: AppearanceSettings["theme"]): string {
  const isDark = theme === "dark" ||
    (theme === "system" && window.matchMedia("(prefers-color-scheme: dark)").matches);
  const colors: Record<string, [string, string]> = {
    page: ["#f4f6f8", "#141b20"],
    surface: ["#ffffff", "#1d272e"],
    surfaceRaised: ["#f9fbfc", "#25323a"],
    text: ["#1c2a36", "#edf4f8"],
    textMuted: ["#657583", "#a7b6c0"],
    border: ["#d8e0e6", "#35454f"],
    topbar: ["#123c62", "#101a22"],
    topbarText: ["#f7fbff", "#edf4f8"],
  };
  return colors[token]?.[isDark ? 1 : 0] ?? "#ffffff";
}

function contrastRatio(foreground: string, background: string): number {
  const luminance = (color: string) => {
    const channels = [1, 3, 5].map((index) => {
      const channel = Number.parseInt(color.slice(index, index + 2), 16) / 255;
      return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * channels[0] + 0.7152 * channels[1] + 0.0722 * channels[2];
  };
  const first = luminance(foreground);
  const second = luminance(background);
  const lighter = Math.max(first, second);
  const darker = Math.min(first, second);
  return (lighter + 0.05) / (darker + 0.05);
}
