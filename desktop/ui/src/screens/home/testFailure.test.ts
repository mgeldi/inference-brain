import { describe, expect, it } from 'vitest';

import { createI18n, de, en } from '../../i18n';
import { testFailureWords } from './testFailure';

// The words of a quick test that did not go through: the service's sentence and code, worded in the
// language of the window, and never the raw body of a refusal.

const SERVICE_SENTENCES: Readonly<Record<string, string>> = {
  not_authorised: 'The background service did not accept the key of this test. Restarting the background service fixes it.',
  gateway_token_unavailable:
    'The background service could not read the key for apps when it started, so it turns every request away. Unlock the system key store and restart the background service.',
  host_forbidden: 'The background service turned the test away because of the address it was sent to. Details are in the logs.',
  key_missing: 'The key for apps was not found in the system key store, so the test was not sent. Restarting the background service creates a new one.',
  key_unreadable: 'The system key store did not answer, so the key could not be read. Unlock it and try again.',
  sample_token_limit: "The model reached the test's 128-token limit without a visible answer. Reduce the reasoning budget or disable thinking and try again.",
  sample_no_content: 'The model returned no visible answer. Try another prompt; details are in the logs.',
};

const RAW = '{"message":"this port demands a bearer token; the request presented none it accepts","type":"inference_gateway","code":"not_authorised"}';

describe('what a failed quick test says', () => {
  it.each(Object.entries(SERVICE_SENTENCES))('says %s in English exactly as the service does', (code, sentence) => {
    const words = testFailureWords({ error: 'whatever the service said', result: { error_code: code } }, createI18n('en'));

    expect(words).toBe(sentence);
  });

  it.each(Object.keys(SERVICE_SENTENCES))('says %s in German, and not in English', (code) => {
    const words = testFailureWords({ error: SERVICE_SENTENCES[code] ?? '', result: { error_code: code } }, createI18n('de'));

    expect(words).not.toBe(SERVICE_SENTENCES[code]);
    expect(words).toMatch(/Hintergrunddienst|Schlüssel|Antwort/);
    expect(words).not.toMatch(/\b(Sie|Ihr|du|dein)\b/i);
  });

  it('never shows the raw body of the port: no braces, no code word, no type', () => {
    for (const language of ['en', 'de'] as const) {
      const words = testFailureWords({ error: 'ignored', result: { error_code: 'not_authorised' } }, createI18n(language));

      for (const raw of ['{', '}', 'inference_gateway', 'not_authorised', 'bearer']) expect(words).not.toContain(raw);
    }
  });

  it('keeps the service\'s own sentence for a code it does not know, and for a failure with none', () => {
    const english = createI18n('en');

    expect(testFailureWords({ error: 'the port is switching models', result: { error_code: 'model_switching' } }, english)).toBe('the port is switching models');
    expect(testFailureWords({ error: 'The model is not ready yet.', result: null }, english)).toBe('The model is not ready yet.');
    expect(testFailureWords({ error: 'The model is not ready yet.' }, english)).toBe('The model is not ready yet.');
  });

  it('says that the test failed, with the pointer to the logs, when nothing else is known', () => {
    expect(testFailureWords({ error: null }, createI18n('en'))).toBe('The test failed. Details are in the logs.');
    expect(testFailureWords({ error: '' }, createI18n('de'))).toBe('Der Test ist fehlgeschlagen. Details stehen in den Logs.');
  });

  it('has an English value for every code that is the service\'s sentence', () => {
    const values = Object.values(en.home.test.failure);

    expect(values.sort()).toEqual(Object.values(SERVICE_SENTENCES).sort());
    expect(Object.keys(de.home.test.failure).sort()).toEqual(Object.keys(en.home.test.failure).sort());
    expect(RAW).toContain('inference_gateway');
  });
});
