import { describe, expect, it } from 'vitest';

import { CATALOG_REFUSALS } from '../../api';
import { createI18n } from '../../i18n';
import { refusalKey } from '../refusalWords';

describe('every_refusal_of_the_catalog_has_words_in_both_languages', () => {
  it('words each of the six the shell sends, and nothing else', () => {
    for (const word of CATALOG_REFUSALS) expect(refusalKey(word), word).not.toBeNull();
    expect(refusalKey('daemon')).toBeNull();
    expect(refusalKey(null)).toBeNull();
    expect(refusalKey(undefined)).toBeNull();
  });

  it('maps each word of the shell to its own message, so that a swapped pair fails here and not only in the browser', () => {
    expect(refusalKey('catalog_foreign')).toBe('refusal.catalogForeign');
    expect(refusalKey('catalog_file')).toBe('refusal.catalogFile');
    expect(refusalKey('daemon_silent')).toBe('refusal.daemonSilent');
    expect(refusalKey('catalog_moved')).toBe('refusal.catalogMoved');
    expect(refusalKey('catalog_missing')).toBe('refusal.catalogMissing');
    expect(refusalKey('catalog_unconfigured')).toBe('refusal.catalogUnconfigured');
  });

  it('says what was and was not done, in plain words, without a socket, a path or a brace', () => {
    for (const language of ['en', 'de'] as const) {
      const { said } = createI18n(language);
      for (const word of CATALOG_REFUSALS) {
        const key = refusalKey(word);
        const words = key === null ? null : said(key);
        expect(words, `${word} in ${language}`).not.toBeNull();
        expect(words, `${word} in ${language}`).not.toMatch(/[{}]|\/|\.sock|daemon/i);
        expect(words, `${word} in ${language}`).toMatch(language === 'en' ? /^Nothing was changed\./ : /^Es wurde nichts geändert\./);
      }
    }
  });

  it('gives a next step to the ones the person can act on, and the logs to the ones only a log explains', () => {
    const en = createI18n('en');
    expect(en.said('refusal.catalogForeign')).toMatch(/open Inference Brain again/);
    expect(en.said('refusal.daemonSilent')).toMatch(/Start it again, then retry\.$/);
    expect(createI18n('de').said('refusal.catalogMoved')).toMatch(/Den Katalog prüfen/);
    expect(en.said('refusal.catalogFile')).toMatch(/Details are in the logs\.$/);
    expect(en.said('refusal.catalogMissing')).toMatch(/Details are in the logs\.$/);
    const de = createI18n('de');
    expect(de.said('refusal.catalogFile')).toMatch(/Details stehen in den Logs\.$/);
  });

  it('does not address the reader in German, as the rest of the app does not', () => {
    const { said } = createI18n('de');
    for (const word of CATALOG_REFUSALS) {
      const key = refusalKey(word);
      expect(key === null ? '' : said(key), word).not.toMatch(/\b(Sie|Ihr|Ihre|Ihnen|du|dein)\b/);
    }
  });
});
