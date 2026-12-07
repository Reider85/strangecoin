import { createI18n } from '../../../../web-kit/ts/i18n';
import en from './en.json';
import ru from './ru.json';
import zh from './zh.json';

export type { Locale } from '../../../../web-kit/ts/i18n';

const i18n = createI18n({ en, ru, zh }, 'sc.faucet.locale');

export const locale = i18n.locale;
export const setLocale = i18n.setLocale;
export const t = i18n.t;
export const localeKeys = i18n.localeKeys;
export const dictionaries: Record<'en' | 'ru' | 'zh', Record<string, string>> = { en, ru, zh };
export function allLocales(): ('en' | 'ru' | 'zh')[] {
  return ['en', 'ru', 'zh'];
}
