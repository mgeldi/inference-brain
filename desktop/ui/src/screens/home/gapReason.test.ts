import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../api/fixtureData';
import { createI18n } from '../../i18n';
import { GAP_REASONS, gapReason } from './gapReason';

const DAEMON_SENTENCE = "Inference Brain does not read this engine's request figures yet; only the public port's own request counts exist.";

describe('the reason an engine reports no speed', () => {
  it('is said in German for every code the window knows, never in the daemon\'s English', () => {
    const german = createI18n('de');

    for (const code of Object.keys(GAP_REASONS)) {
      const sentence = gapReason(code, DAEMON_SENTENCE, german);

      expect(sentence, code).not.toBe('');
      expect(sentence, code).not.toBe(DAEMON_SENTENCE);
      expect(sentence, code).not.toMatch(/does not read|request figures|public port/i);
    }
    expect(gapReason('not_read', DAEMON_SENTENCE, german)).toMatch(/liest die Anfragezahlen/);
  });

  it('is the same words as the daemon in English, so that the two cannot drift apart', async () => {
    const scenario = await loadScenario('notel');
    const gap = scenario.dashboard?.status.request_telemetry.gap;

    expect(gap?.code).toBe('not_read');
    expect(gapReason('not_read', gap?.reason ?? '', createI18n('en'))).toBe(gap?.reason);
  });

  it('falls back to the daemon\'s sentence for a code it does not know', () => {
    expect(gapReason('a_new_reason', 'Some new reason.', createI18n('de'))).toBe('Some new reason.');
  });
});
