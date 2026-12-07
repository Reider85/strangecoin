import { describe, expect, it } from 'vitest';
import { dictionaries, localeKeys } from '../src/i18n';

describe('faucet i18n', () => {
  it('has identical key sets in en, ru and zh', () => {
    const en = localeKeys();
    expect(en.length).toBeGreaterThan(40);
    for (const name of ['ru', 'zh']) {
      expect(Object.keys(dictionaries[name as 'ru' | 'zh']).sort()).toEqual(en);
    }
  });

  it('has no empty translations', () => {
    for (const [name, dictionary] of Object.entries(dictionaries)) {
      for (const [key, value] of Object.entries(dictionary)) {
        expect(value.length, `${name}:${key}`).toBeGreaterThan(0);
      }
    }
  });
});
