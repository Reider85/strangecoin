import { describe, expect, it } from 'vitest';
import { allLocales, dictionaries, localeKeys, t } from '../src/i18n';

describe('i18n parity (en/ru/zh)', () => {
  it('has 100% key coverage in all locales', () => {
    const keys = localeKeys();
    expect(keys.length).toBeGreaterThan(100);
    for (const lang of allLocales()) {
      expect(Object.keys(dictionaries[lang]).sort()).toEqual(keys);
      for (const key of keys) expect(dictionaries[lang][key].length).toBeGreaterThan(0);
    }
  });

  it('interpolates variables deterministically', () => {
    expect(t('address.scanNotice', { count: '1000' })).toContain('1000');
    expect(t('nonexistent.key')).toBe('nonexistent.key');
  });
});
