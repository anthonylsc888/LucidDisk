import { createContext, useCallback, useContext, useState } from "react";
import { de } from "../locales/de";
import { en, type TranslationKey, type Translations } from "../locales/en";
import { es } from "../locales/es";
import { fr } from "../locales/fr";
import { it } from "../locales/it";
import { ja } from "../locales/ja";
import { pt } from "../locales/pt";
import { zh } from "../locales/zh";

export type LocaleId = "en" | "fr" | "es" | "de" | "pt" | "it" | "ja" | "zh";

export const LOCALES: { id: LocaleId; label: string }[] = [
  { id: "en", label: "English" },
  { id: "fr", label: "Français" },
  { id: "es", label: "Español" },
  { id: "de", label: "Deutsch" },
  { id: "pt", label: "Português" },
  { id: "it", label: "Italiano" },
  { id: "ja", label: "日本語" },
  { id: "zh", label: "简体中文" },
];

const DICTS: Record<LocaleId, Translations> = { en, fr, es, de, pt, it, ja, zh };
const KEY = "luciddisk.locale";
const VALID = new Set<LocaleId>(["en", "fr", "es", "de", "pt", "it", "ja", "zh"]);

function getStored(): LocaleId {
  try {
    const raw = window.localStorage.getItem(KEY) as LocaleId | null;
    if (raw && VALID.has(raw)) return raw;
  } catch {}
  return "en";
}

function interpolate(str: string, vars?: Record<string, string | number>): string {
  if (!vars) return str;
  return str.replace(/\{(\w+)\}/g, (_, k) =>
    vars[k] !== undefined ? String(vars[k]) : `{${k}}`
  );
}

interface I18nCtx {
  locale: LocaleId;
  setLocale: (l: LocaleId) => void;
  t: (k: TranslationKey, vars?: Record<string, string | number>) => string;
}

const Ctx = createContext<I18nCtx>({
  locale: "en",
  setLocale: () => {},
  t: (k) => en[k],
});

export function I18nProvider({ children }: { children: React.ReactNode }) {
  const [locale, setLocaleState] = useState<LocaleId>(getStored);

  const setLocale = useCallback((l: LocaleId) => {
    setLocaleState(l);
    document.documentElement.lang = l;
    try {
      window.localStorage.setItem(KEY, l);
    } catch {}
  }, []);

  const t = useCallback(
    (k: TranslationKey, vars?: Record<string, string | number>) => {
      const raw = DICTS[locale]?.[k] ?? en[k] ?? k;
      return interpolate(raw, vars);
    },
    [locale]
  );

  return <Ctx.Provider value={{ locale, setLocale, t }}>{children}</Ctx.Provider>;
}

export function useI18n() {
  return useContext(Ctx);
}
