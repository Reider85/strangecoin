import { describe, expect, it } from 'vitest';
import { allLocales, dictionaries, localeKeys, setLocale, t } from '../src/i18n';

describe('i18n parity (en/ru/zh)', () => {
  it('has identical non-empty keys across all locales', () => {
    const keys = localeKeys();
    expect(keys.length).toBeGreaterThan(80);
    for (const language of allLocales()) {
      expect(Object.keys(dictionaries[language]).sort()).toEqual(keys);
      for (const key of keys) expect(dictionaries[language][key].length).toBeGreaterThan(0);
    }
  });

  it('interpolates deterministically and falls back to the key', () => {
    setLocale('en');
    expect(t('no.such.key')).toBe('no.such.key');
    expect(t('label.agentId')).toBe('Agent id');
  });
});
