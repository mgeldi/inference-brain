import { describe, expect, it } from 'vitest';

import { TOAST_HOLD_MAX_MS, TOAST_HOLD_MS, holdMs } from '../../components/ui/Toast';

// N5 of build A's acceptance: a refusal that changed nothing told its reason in two sentences and
// left after five seconds, before it was read. Every toast that leaves by itself stays as long as
// its words take to read, within bounds.

describe('the hold of a toast that leaves by itself', () => {
  it('is the least hold for a short confirmation', () => {
    expect(holdMs({ title: 'Swift 1.5 IQ3_S is the default model now' })).toBe(TOAST_HOLD_MS);
  });

  it('grows with the words, so that a two-sentence refusal is read before it goes', () => {
    const title = 'Edge0 eigen nicht geändert';
    const description =
      'Die Datei ist schon das Modell von „Edge0 145B Q3_K“. Es wurde nichts geändert: einen anderen Ordner wählen oder die Karte entfernen.';
    const hold = holdMs({ title, description });
    expect(title.length + description.length).toBeGreaterThan(150);
    expect(hold).toBeGreaterThanOrEqual(10_000);
    expect(hold).toBeGreaterThan(holdMs({ title }));
  });

  it('never keeps a long toast forever', () => {
    expect(holdMs({ title: 'x', description: 'y'.repeat(2000) })).toBe(TOAST_HOLD_MAX_MS);
  });
});
