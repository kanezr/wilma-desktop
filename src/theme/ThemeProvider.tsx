import { useEffect, type ReactNode } from "react";
import { useAppStore } from "../app/store";
import { useAppearanceStore } from "./appearanceStore";
import { themeTokens } from "./tokens";

interface ThemeProviderProps {
  children: ReactNode;
}

export function ThemeProvider({ children }: ThemeProviderProps) {
  const themeMode = useAppStore((state) => state.themeMode);
  const settings = useAppearanceStore((state) => state.settings);
  const backgroundDataUrl = useAppearanceStore((state) => state.backgroundDataUrl);

  useEffect(() => {
    const root = document.documentElement;
    const mediaQuery = window.matchMedia("(prefers-color-scheme: dark)");
    const activeMode = settings?.theme ?? themeMode;

    const applyTheme = () => {
      const activeTheme =
        activeMode === "system"
          ? mediaQuery.matches
            ? "dark"
            : "light"
          : activeMode;
      const tokens = themeTokens[activeTheme];
      const colors = settings?.colors;
      const background = settings?.background;
      const presets: Record<string, string> = {
        aurora:
          "radial-gradient(ellipse at 18% 12%, #d7d9ff 0, transparent 44%), radial-gradient(ellipse at 85% 22%, #d0f0ec 0, transparent 43%), linear-gradient(140deg, #f8f6ff, #eaf5f3)",
        sunset:
          "radial-gradient(ellipse at 15% 15%, #ffd1b8 0, transparent 45%), linear-gradient(145deg, #fff1dc, #edc3d6 65%, #b8c5ed)",
        meadow:
          "radial-gradient(ellipse at 20% 5%, #d9efbf 0, transparent 46%), linear-gradient(145deg, #f0f5d8, #b9d6c6)",
        ocean:
          "radial-gradient(ellipse at 70% 8%, #a9d8e6 0, transparent 48%), linear-gradient(145deg, #e5f1f8, #a5bce0)",
        cream:
          "radial-gradient(ellipse at 15% 10%, #fff8df 0, transparent 48%), linear-gradient(145deg, #f5ebd6, #e9d9c4)",
        slate:
          "radial-gradient(ellipse at 82% 18%, #526679 0, transparent 48%), linear-gradient(145deg, #263747, #131c26)",
      };
      const image = background?.preset === "image" && backgroundDataUrl
        ? `url("${backgroundDataUrl}")`
        : background && background.preset !== "image" && background.preset !== "none"
          ? presets[background.preset] ?? "none"
          : "none";
      const baseSurface = colors?.surface ?? tokens.surface;
      const baseRaised = colors?.surfaceRaised ?? tokens.surfaceRaised;
      const tileOpacity = settings?.surface === "solid" ? 100 : settings?.tileOpacity ?? 90;

      root.dataset.theme = activeTheme;
      root.style.setProperty("--accent", settings?.accent ?? tokens.accent);
      root.style.setProperty(
        "--accentStrong",
        `color-mix(in srgb, var(--accent) 78%, ${activeTheme === "dark" ? "#ffffff" : "#111827"})`,
      );
      root.style.setProperty("--page", colors?.page ?? tokens.page);
      root.style.setProperty(
        "--surface",
        `color-mix(in srgb, ${baseSurface} ${tileOpacity}%, transparent)`,
      );
      root.style.setProperty(
        "--surfaceRaised",
        `color-mix(in srgb, ${baseRaised} ${tileOpacity}%, transparent)`,
      );
      root.style.setProperty("--surfaceBase", baseSurface);
      root.style.setProperty("--text", colors?.text ?? tokens.text);
      root.style.setProperty("--textMuted", colors?.textMuted ?? tokens.textMuted);
      root.style.setProperty("--border", colors?.border ?? tokens.border);
      root.style.setProperty("--shadow", tokens.shadow);
      root.style.setProperty("--topbar", colors?.topbar ?? tokens.topbar);
      root.style.setProperty("--topbarText", colors?.topbarText ?? tokens.topbarText);
      root.style.setProperty(
        "--corner-radius",
        `${settings?.cornerRadius ?? 22}px`,
      );
      root.style.setProperty(
        "--font-scale",
        settings?.fontSize === "small" ? "14px" : settings?.fontSize === "large" ? "17px" : "15px",
      );
      root.style.setProperty(
        "--density-gap",
        settings?.density === "compact" ? "12px" : settings?.density === "large" ? "24px" : "17px",
      );
      root.style.setProperty("--surface-blur", settings?.surface === "glass" ? "14px" : "0px");
      root.style.setProperty("--background-image", image);
      root.style.setProperty("--background-size", background?.fit === "tile" ? "auto" : background?.fit ?? "cover");
      root.style.setProperty("--background-repeat", background?.fit === "tile" ? "repeat" : "no-repeat");
      root.style.setProperty("--background-blur", `${background?.blur ?? 0}px`);
      root.style.setProperty(
        "--background-dim-color",
        `color-mix(in srgb, #000000 ${background?.dim ?? 0}%, transparent)`,
      );
      root.style.setProperty(
        "--background-tint-color",
        `color-mix(in srgb, ${background?.tint ?? settings?.accent ?? tokens.accent} ${background?.tintOpacity ?? 0}%, transparent)`,
      );
    };

    applyTheme();
    if (activeMode === "system") {
      mediaQuery.addEventListener("change", applyTheme);
      return () => mediaQuery.removeEventListener("change", applyTheme);
    }
  }, [themeMode, settings, backgroundDataUrl]);

  return (
    <>
      <div className="theme-backdrop" aria-hidden="true" />
      {children}
    </>
  );
}
