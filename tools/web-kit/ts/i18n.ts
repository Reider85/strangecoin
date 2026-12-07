//! Shared i18n loader for Strangecoin web products (ADR-0031 Amendment F).
//!
//! Dictionaries stay in each SPA so their key sets can be checked there; the
//! locale detection/interpolation logic is shared and deterministic.

import { createSignal } from 'solid-js';

export type Locale = 'en' | 'ru' | 'zh';
export const allLocales: Locale[] = ['en', 'ru', 'zh'];

export type Translator = (key: string, vars?: Record<string, string>) => string;

export interface I18n {
  locale: () => Locale;
  setLocale: (locale: Locale) => void;
  t: Translator;
  localeKeys: () => string[];
}

export function createI18n(
  dictionaries: Record<Locale, Record<string, string>>,
  storageKey = 'sc.locale',
): I18n {
  function detectLocale(): Locale {
    try {
      const saved = localStorage.getItem(storageKey);
      if (saved === 'en' || saved === 'ru' || saved === 'zh') return saved;
      const browser = (navigator.language || 'en').slice(0, 2).toLowerCase();
      if (browser === 'ru' || browser === 'zh') return browser;
    } catch {
      // Non-browser contexts use the deterministic default.
    }
    return 'en';
  }

  const [locale, setLocale] = createSignal<Locale>(detectLocale());

  function t(key: string, vars: Record<string, string> = {}): string {
    const raw = dictionaries[locale()][key] ?? dictionaries.en[key] ?? key;
    return raw.replace(/\{(\w+)\}/g, (_match, name: string) => vars[name] ?? `{${name}}`);
  }

  return {
    locale,
    setLocale,
    t,
    localeKeys: () => Object.keys(dictionaries.en).sort(),
  };
}
