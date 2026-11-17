// Found in a live run (RTX 5090, 92 GB of RAM, Swift 1.5 IQ3_S on Strata at 1M): the page said
// "Fits · 29.9 GB graphics card · 61.7 GB system memory · 0.9 GB free", the engine started, and the
// system's out-of-memory guard ended it when a request came, because the programs running beside it
// held the rest of the memory. The daemon judges by the host's total memory; the page knows what the
// programs running now hold, and compares what the launch leaves with the one reserve the library
// serves (`ram.reserve_mib`, `launcher::fit::ram_margin`).
import { describe, expect, it } from 'vitest';

import type { ProfilePreview } from '../../../api/preview';
import { NBSP, createI18n } from '../../../i18n';
import { verdictWords } from '../EstimateRail';
import { railOf, ramShortOf, type RailContext } from '../rail';
import { previewOf } from './reachFixtures';

const GIB = 1024;
const TOTAL = 92 * GIB;
/** 29.4 GB of the memory is the other programs'. */
const OTHERS = Math.round(29.4 * GIB);
const RESERVE = 4_710;

/** The Strata preview of the live row at `ramGb` of system memory: no resident estimate, the host as it was. */
function preview(reserve: number | null = RESERVE): ProfilePreview {
  const base = previewOf('strata');
  return {
    ...base,
    estimate: { ...base.estimate, total_mib: null },
    verdict: { state: 'unknown' },
    gpu: { total_mib: 32_607, free_mib: 31_700, held_by_model_mib: null },
    ram: { total_mib: TOTAL, free_mib: TOTAL - OTHERS, reserve_mib: reserve },
  };
}

function context(ramGb: number, usedMib = OTHERS): RailContext {
  return {
    plan: { cardMib: Math.round(29.9 * GIB), ramMib: Math.round(ramGb * GIB), verdict: 'gpu' },
    card: null,
    ramModelMib: 0,
    staging: true,
    host: { totalMib: TOTAL, usedMib },
  };
}

/** The words as they read: the figures keep their unit with a no-break space. */
const plain = (text: string | null): string | null => text?.replaceAll(NBSP, ' ') ?? null;
const en = createI18n('en');
const de = createI18n('de');

describe('a launch the daemon says fits, with the programs running now counted', () => {
  it('says "not enough free now" at the 1M stop of the live figures, in both languages, and why', () => {
    const rail = railOf(preview(), context(61.7));
    const words = verdictWords(rail, en);
    expect(words.state).toBe('half');
    expect(words.statement).toBe('Not enough free now');
    expect(plain(words.meta)).toBe('needs 61.7 GB of system memory · 62.6 GB free now, 4.6 GB must stay free · the system may otherwise close other programs');
    const german = verdictWords(rail, de);
    expect(german.statement).toBe('Jetzt nicht genug frei');
    expect(plain(german.meta)).toBe('braucht 61,7 GB Arbeitsspeicher · jetzt 62,6 GB frei, 4,6 GB müssen frei bleiben · das System kann sonst andere Programme beenden');
    expect(words.statement).not.toBe('Fits');
  });

  it('still says "fits" at a stop that leaves the reserve (the 512K stop of the same row)', () => {
    const words = verdictWords(railOf(preview(), context(48)), en);
    expect(words.statement).toBe('Fits');
    expect(words.state).toBe('ready');
  });

  it('says "fits" where the programs running now hold nothing the reserve would miss', () => {
    expect(verdictWords(railOf(preview(), context(61.7, 8 * GIB)), en).statement).toBe('Fits');
  });

  it('reads no reserve and no host as no shortage, never as one', () => {
    expect(verdictWords(railOf(preview(null), context(61.7)), en).statement).toBe('Fits');
    const unread = { ...preview(), ram: { total_mib: null, free_mib: null, reserve_mib: null } };
    expect(verdictWords(railOf(unread, { ...context(61.7), host: null }), en).statement).toBe('Fits');
  });

  it('is a function of the rail alone: what the launch holds, what the host has for it, the reserve', () => {
    const rail = railOf(preview(), context(61.7));
    const short = ramShortOf(rail.plan, rail.ram);
    expect(short).not.toBeNull();
    expect(short?.reserveMib).toBe(RESERVE);
    expect(short?.needMib).toBe(Math.round(61.7 * GIB));
    expect(ramShortOf(null, rail.ram)).toBeNull();
    expect(ramShortOf({ cardMib: 100, ramMib: 0, verdict: 'gpu' }, rail.ram)).toBeNull();
  });

  it('leaves the running model alone: its own memory is given back by a restart', () => {
    // The model runs and holds 61.7 GB; the programs beside it hold 29.4 GB. Staging another size
    // counts only the others against the reserve: 62.6 GB are the launch's to take.
    const running: RailContext = { ...context(48), ramModelMib: Math.round(61.7 * GIB), ramOwn: true, host: { totalMib: TOTAL, usedMib: OTHERS + Math.round(61.7 * GIB) } };
    expect(verdictWords(railOf(preview(), running), en).statement).toBe('Fits');
    const bigger: RailContext = { ...running, plan: { cardMib: 30_000, ramMib: Math.round(61.7 * GIB), verdict: 'gpu' } };
    expect(verdictWords(railOf(preview(), bigger), en).statement).toBe('Not enough free now');
  });
});
