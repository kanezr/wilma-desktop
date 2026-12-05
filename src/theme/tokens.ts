export interface ThemeTokens {
  accent: string;
  accentStrong: string;
  page: string;
  surface: string;
  surfaceRaised: string;
  text: string;
  textMuted: string;
  border: string;
  shadow: string;
  topbar: string;
  topbarText: string;
}

export const themeTokens: Record<"light" | "dark", ThemeTokens> = {
  light: {
    accent: "#1d527c",
    accentStrong: "#123c62",
    page: "#f4f6f8",
    surface: "#ffffff",
    surfaceRaised: "#f9fbfc",
    text: "#1c2a36",
    textMuted: "#657583",
    border: "#d8e0e6",
    shadow: "rgba(27, 47, 64, 0.1)",
    topbar: "#123c62",
    topbarText: "#f7fbff",
  },
  dark: {
    accent: "#8fc5ec",
    accentStrong: "#b1dafa",
    page: "#141b20",
    surface: "#1d272e",
    surfaceRaised: "#25323a",
    text: "#edf4f8",
    textMuted: "#a7b6c0",
    border: "#35454f",
    shadow: "rgba(0, 0, 0, 0.28)",
    topbar: "#101a22",
    topbarText: "#edf4f8",
  },
};
