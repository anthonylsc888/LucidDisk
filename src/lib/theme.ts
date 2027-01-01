export type ThemeId = "graphite" | "light";

export interface ThemeOption {
  id: ThemeId;
  label: string;
  swatch: string;
  kind: "dark" | "light";
}

export const THEMES: ThemeOption[] = [
  { id: "graphite", label: "Graphite", swatch: "#0f0f12", kind: "dark" },
  { id: "light", label: "Light", swatch: "#f6f7f9", kind: "light" },
];

const KEY = "luciddisk.theme";

export function getThemeById(id: ThemeId): ThemeOption {
  return THEMES.find((t) => t.id === id) ?? THEMES[0];
}

export function getStoredTheme(): ThemeId {
  try {
    const raw = window.localStorage.getItem(KEY) as ThemeId | null;
    if (raw === "graphite" || raw === "light") return raw;
  } catch {}
  return "graphite";
}

export function applyTheme(id: ThemeId): void {
  const theme = getThemeById(id);
  document.documentElement.setAttribute("data-theme", theme.id);
  document.documentElement.classList.toggle("dark", theme.kind === "dark");
  try {
    window.localStorage.setItem(KEY, theme.id);
  } catch {}
  window.dispatchEvent(new CustomEvent<ThemeOption>("luciddisk-theme-change", { detail: theme }));
}
