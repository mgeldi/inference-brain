import { describe, expect, it } from 'vitest';

import { contextShortIn, contextShortOf, contextThatFits } from './contextShort';

const refusal = (tokens: number, need: number, free: number): string =>
  `muse did not load: --max-context ${String(tokens)} needs ${String(need)} MiB, ${String(free)} MiB available; lower --max-context`;

describe('a memory the card has no room for', () => {
  it('is read from the sentence of the engine, and from no other', () => {
    expect(contextShortIn(refusal(1_048_576, 11_725, 10_774))).toEqual({ tokens: 1_048_576, needMib: 11_725, freeMib: 10_774 });
    for (const other of ['', 'cudaMalloc failed: out of memory', 'needs 11725 MiB, 10774 MiB available', refusal(0, 5, 1), refusal(4096, 1, 5)]) {
      expect(contextShortIn(other)).toBeNull();
    }
  });

  it('is told of the model that stayed stopped only', () => {
    const startup = { last_error: refusal(1_048_576, 11_710, 11_667) };
    expect(contextShortOf({ startup, recovery: { failed_model: 'muse' } })?.model).toBe('muse');
    expect(contextShortOf({ startup, recovery: null })).toBeNull();
    expect(contextShortOf({ startup: null, recovery: { failed_model: 'muse' } })).toBeNull();
  });

  // The three refusals of one model on an RTX 5090 with Basalt 0.11, whose memory costs 6.9 KiB a token.
  it.each([
    [11_725, 10_774],
    [11_723, 11_420],
    [11_710, 11_667],
  ])('offers one that fits in the measured refusal of %i MiB with %i free', (need, free) => {
    const offered = contextThatFits({ tokens: 1_048_576, needMib: need, freeMib: free }) ?? 0;
    const needs = need - ((1_048_576 - offered) * 6.9) / 1024;
    expect(offered).toBeGreaterThan(700_000);
    expect(offered % 8192).toBe(0);
    expect(free - needs).toBeGreaterThan(250);
  });

  it('offers none where hardly anything is free', () => {
    expect(contextThatFits({ tokens: 32_768, needMib: 4301, freeMib: 1057 })).toBeNull();
    expect(contextThatFits({ tokens: 32_768, needMib: 4301, freeMib: 0 })).toBeNull();
  });
});
