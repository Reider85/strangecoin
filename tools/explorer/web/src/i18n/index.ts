import { createSignal } from 'solid-js';
import en from './en.json';
import ru from './ru.json';
import zh from './zh.json';

export type Locale = 'en' | 'ru' | 'zh';

export const dictionaries: Record<Locale, Record<string, string>> = { en, ru, zh };

function detectLocale(): Locale {
  try {
    const saved = localStorage.getItem('sc.locale');
    if (saved === 'en' || saved === 'ru' || saved === 'zh') return saved;
    const browser = (navigator.language || 'en').slice(0, 2).toLowerCase();
    if (browser === 'ru' || browser === 'zh') return browser;
  } catch {
    // Non-browser contexts use the deterministic default.
  }
  return 'en';
}

export const [locale, setLocale] = createSignal<Locale>(detectLocale());

export function t(key: string, vars: Record<string, string> = {}): string {
  const raw = dictionaries[locale()][key] ?? dictionaries.en[key] ?? key;
  return raw.replace(/\{(\w+)\}/g, (_match, name: string) => vars[name] ?? `{${name}}`);
}

export function localeKeys(): string[] {
  return Object.keys(dictionaries.en).sort();
}

export function allLocales(): Locale[] {
  return ['en', 'ru', 'zh'];
}
