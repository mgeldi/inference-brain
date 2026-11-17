// A Qwen3 0.6B file states 40K, the slider offered 256K, the launch reserved the whole card
// while the engine capped every slot at 40K, the verdict said "Tight" for a launch that needs more
// than is free, and a preset said "partly in RAM ⚠ 0.0 GB". The slider stops at the model's ceiling,
// and the words follow the figures.
import { describe, expect, it } from 'vitest';

import type { CostOption } from '../../../api/costs';
import { createI18n } from '../../../i18n';
import { LADDER, TOKENS_PER_K, stopsFor } from '../context';
import { spillsInWords } from '../costs';
import { reservesCard, verdictWords } from '../EstimateRail';
import type { RailModel } from '../rail';

const K40 = 40 * TOKENS_PER_K;
const GIB = 1024;

describe('the memory slider stops at the longest memory the model reads', () => {
  it('leaves out the ladder past the ceiling and offers the ceiling itself', () => {
    const stops = stopsFor([32 * TOKENS_PER_K], K40);
    expect(stops.at(-1)).toBe(K40);
    expect(stops.filter((stop) => stop > K40)).toEqual([]);
    expect(stops).toContain(32 * TOKENS_PER_K);
  });

  it('keeps a value the row or the running launch already has past the ceiling reachable', () => {
    expect(stopsFor([256 * TOKENS_PER_K], K40)).toContain(256 * TOKENS_PER_K);
  });

  it('offers the whole ladder when the ceiling is unknown', () => {
    expect(stopsFor([], null)).toEqual(LADDER);
    expect(stopsFor([], 0)).toEqual(LADDER);
  });
});

function rail(totalMib: number, availableMib: number, capacityMib = 32 * GIB): RailModel {
  const parts = { weights: 0, cache: 0, engine: 0, other: 0, over: 0 };
  return {
    capacityMib,
    plan: null,
    modelMib: null,
    measured: false,
    totalMib,
    otherMib: 0,
    usedMib: totalMib,
    parts,
    drawn: parts,
    verdict: { kind: 'tight', availableMib },
    ram: { totalMib: null, modelMib: 0, otherMib: 0, reserveMib: null },
  };
}

describe('the verdict words follow the figures', () => {
  const en = createI18n('en');
  it('says "not enough free now" for a launch the empty card holds', () => {
    const words = verdictWords(rail(30.6 * GIB, 29.9 * GIB), en);
    expect(words.statement).toBe('Not enough free now');
    expect(words.meta).toMatch(/needs 30\.6\sGB · 29\.9\sGB free now/u);
    expect(words.statement).not.toContain('Tight');
  });

  it('says the card is too small when the launch is past the whole card', () => {
    const words = verdictWords(rail(40 * GIB, 29.9 * GIB), en);
    expect(words.statement).toBe('Larger than the graphics card');
    expect(words.meta).toContain('system memory');
  });

  it('has the words in German', () => {
    expect(verdictWords(rail(30.6 * GIB, 29.9 * GIB), createI18n('de')).statement).toBe('Jetzt nicht genug frei');
  });
});

describe('an engine that takes a share of the card (WIN-249)', () => {
  it('gives no false reason for having no estimate', () => {
    // The vLLM page said "part of the model sits in system memory, or the size of its file is not
    // known" for a 1.4 GB model on the card; the page names vLLM's own share of the card instead.
    const unknown: RailModel = { ...rail(0, 0), totalMib: null, verdict: { kind: 'unknown', why: 'no-estimate' } };
    expect(reservesCard({ backend_kind: 'vllm' })).toBe(true);
    expect(reservesCard({ backend_kind: 'llama-cpp' })).toBe(false);
    expect(verdictWords(unknown, createI18n('en'), true).reason).toBeNull();
    expect(verdictWords(unknown, createI18n('en')).reason).toContain('system memory');
  });
});

describe('a preset says it spills only with a figure that shows', () => {
  const option = (spills: boolean, ram: number | null): CostOption =>
    ({ spills, weights_ram_mib: ram }) as unknown as CostOption;
  it('reads 0.0 GB in system memory as no spill', () => {
    expect(spillsInWords(option(true, 0))).toBe(false);
    expect(spillsInWords(option(true, 20))).toBe(false);
  });
  it('keeps a real spill, and one without a figure', () => {
    expect(spillsInWords(option(true, 2 * GIB))).toBe(true);
    expect(spillsInWords(option(true, null))).toBe(true);
    expect(spillsInWords(option(false, 2 * GIB))).toBe(false);
  });
});
