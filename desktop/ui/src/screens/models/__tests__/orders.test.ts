import { beforeAll, describe, expect, it } from 'vitest';

import type { ModelRow } from '../../../api';
import { loadScenario } from '../../../api/fixtureData';
import { liveStateOf } from '../../../app/liveState';
import { createI18n } from '../../../i18n';
import type { FitKind } from '../fit';
import { buildItems, type ModelItem } from '../items';
import { ordered, type Sort } from '../list';
import { measurable, measuredOf } from '../measured';
import { measuredLineOf } from '../words';

// The rules of the orders that read what a model is and what this PC measured of it, over rows that
// look like the owner's: a mixture of experts with 80 billion parameters of which 6 are active (a
// Strata model), a dense 27B, the same file served at 262K, 500K and 1M of context, and rows nobody
// has measured. The scenario row is only the shell of a ModelItem; every figure a case is about is
// stated by the case.

interface Figures {
  /** The catalog's active parameters. */
  readonly active?: number | null;
  /** The total the daemon read of the file's header. */
  readonly total?: number | null;
  readonly file?: string;
  readonly context?: number;
  readonly fit?: FitKind;
  readonly bytes?: number | null;
  readonly name?: string;
  /** The measured averages: decode, prompt, sessions. */
  readonly speed?: { readonly decode: number | null; readonly prompt: number | null; readonly sessions?: number; readonly decodeTokens?: number };
  readonly tier?: string;
  readonly status?: 'measured' | 'unmeasured' | 'unavailable';
  readonly live?: boolean;
  readonly archived?: boolean;
}

let shell: ModelItem;

beforeAll(async () => {
  const loaded = await loadScenario('ready');
  if (loaded.dashboard === null) throw new Error('this scenario has a dashboard');
  const live = liveStateOf({ connection: loaded.connection, dashboard: loaded.dashboard, product: loaded.product });
  const first = buildItems({ dashboard: loaded.dashboard, product: loaded.product, live }).find((item) => item.key === 'aster-35b-a3b');
  if (first === undefined) throw new Error('the ready scenario has aster-35b-a3b');
  shell = first;
});

function history(speed: NonNullable<Figures['speed']>, status: 'measured' | 'unmeasured' | 'unavailable'): ModelRow['performance_history'] {
  return {
    model: 'x',
    electricity_rate: null,
    status,
    profile: null,
    history:
      status === 'measured'
        ? {
            prompt_tps: speed.prompt,
            decode_tps: speed.decode,
            prompt_tokens: 9000,
            decode_tokens: speed.decodeTokens ?? 9000,
            prompt_seconds: 10,
            decode_seconds: 20,
            sessions: speed.sessions ?? 3,
            last_used_ms: null,
          }
        : null,
    peak_vram_mib: null,
    other_profiles: 0,
    error: null,
  };
}

/** One model of the list, on the card's `gpu` verdict unless the case says another. */
function item(key: string, figures: Figures = {}): ModelItem {
  const { speed, status = speed === undefined ? 'unmeasured' : 'measured' } = figures;
  const row: ModelRow = {
    ...shell.row,
    key,
    display_name: figures.name ?? key,
    file: figures.file ?? `${key}.gguf`,
    context: figures.context ?? 262_144,
    active_parameters_b: figures.active ?? null,
    total_parameters_b: figures.total ?? null,
    artifact_bytes: figures.bytes === undefined ? 20 * 1024 ** 3 : figures.bytes,
    speed_tier: figures.tier ?? 'unknown',
    performance_history: history(speed ?? { decode: null, prompt: null }, status),
  };
  return {
    ...shell,
    key,
    name: figures.name ?? key,
    row,
    haystack: key,
    live: figures.live === true ? { kind: 'ready', glyph: 'ready', label: 'state.ready' } : null,
    approval: false,
    download: null,
    archived: figures.archived ?? false,
    group: 'ready',
    fit: { ...shell.fit, kind: figures.fit ?? 'gpu' },
  };
}

const keys = (items: readonly ModelItem[]): readonly string[] => items.map((one) => one.key);
const sorted = (items: readonly ModelItem[], sort: Sort): readonly string[] => keys(ordered(items, sort, 'en'));

// The Strata Swift as the owner's PC serves it: the header of the file states 177 billion
// parameters, the catalog 6 active ones; the dense Swarm 27B states neither a total (a directory)
// and the catalog 27.
const SWIFT = { total: 176.9, active: 6, fit: 'system', speed: { decode: 173, prompt: 3635, sessions: 26 } } as const;
const SWARM = { active: 27, fit: 'gpu', speed: { decode: 206, prompt: 8483, sessions: 12 } } as const;

describe('the recommended order ranks a model by its total parameters', () => {
  it('a mixture of experts of 177 billion stands above a dense 27B that answers faster', () => {
    const rows = [item('swarm-27b', SWARM), item('swift', SWIFT)];
    expect(sorted(rows, 'recommended')).toEqual(['swift', 'swarm-27b']);
  });

  it('an 80B-A6B Strata model stands above a 27B dense one, and a 27B dense above a 27B-A3B', () => {
    const rows = [
      item('dense-27b', { active: 27, speed: { decode: 40, prompt: 900 } }),
      item('moe-27b-a3b', { total: 27, active: 3, speed: { decode: 120, prompt: 900 } }),
      item('moe-80b-a6b', { total: 80, active: 6, fit: 'system', speed: { decode: 30, prompt: 900 } }),
    ];
    // 80 first; 27 and 27 tie on parameters, and the faster of the two (the MoE at 120) goes first.
    expect(sorted(rows, 'recommended')).toEqual(['moe-80b-a6b', 'moe-27b-a3b', 'dense-27b']);
  });

  it('a row with a total uses it, one without uses the catalog\'s active parameters, one with neither is the smallest', () => {
    const rows = [
      item('nothing', { speed: { decode: 99, prompt: 1 } }),
      item('active-only-40', { active: 40, speed: { decode: 20, prompt: 1 } }),
      item('total-60-active-3', { total: 60, active: 3, speed: { decode: 20, prompt: 1 } }),
    ];
    expect(sorted(rows, 'recommended')).toEqual(['total-60-active-3', 'active-only-40', 'nothing']);
  });

  it('what does not run well stays behind every model that does, however large', () => {
    const rows = [
      item('huge-too-big', { total: 400, fit: 'too-big', speed: { decode: 90, prompt: 1 } }),
      item('huge-but-slow', { total: 300, speed: { decode: 9, prompt: 1 } }),
      item('small-and-quick', { total: 4, speed: { decode: 150, prompt: 1 } }),
    ];
    expect(sorted(rows, 'recommended')).toEqual(['small-and-quick', 'huge-but-slow', 'huge-too-big']);
  });
});

describe('the variants of one model file stand together, the larger context first', () => {
  const FILE = 'Strata-Swift/Swift-IQ3_S-00001-of-00002.gguf';
  const variant = (key: string, context: number, decode: number): ModelItem =>
    item(key, { ...SWIFT, file: FILE, context, speed: { decode, prompt: 3600, sessions: 9 } });

  it('1M before 500K before 262K, whatever the catalog\'s order and whichever answered faster', () => {
    const rows = [variant('swift-262k', 262_144, 190), variant('swift-1m', 1_048_576, 150), variant('swift-500k', 512_000, 173)];
    expect(sorted(rows, 'recommended')).toEqual(['swift-1m', 'swift-500k', 'swift-262k']);
  });

  it('the variants are not split by another model of the same size, and the file whose rows are faster goes first', () => {
    const rows = [
      variant('swift-262k', 262_144, 100),
      item('other-177b', { ...SWIFT, file: 'Other/other-177b.gguf', speed: { decode: 120, prompt: 100 } }),
      variant('swift-1m', 1_048_576, 80),
      variant('swift-500k', 512_000, 90),
    ];
    // Both files are 177 billion; the other file's 120 beats the best row of Swift's three (100).
    expect(sorted(rows, 'recommended')).toEqual(['other-177b', 'swift-1m', 'swift-500k', 'swift-262k']);
    // The same rows with a faster Swift variant: the file stays together, the other file follows it.
    const faster = [
      variant('swift-262k', 262_144, 100),
      item('other-177b', { ...SWIFT, file: 'Other/other-177b.gguf', speed: { decode: 120, prompt: 100 } }),
      variant('swift-1m', 1_048_576, 80),
      variant('swift-500k', 512_000, 130),
    ];
    expect(sorted(faster, 'recommended')).toEqual(['swift-1m', 'swift-500k', 'swift-262k', 'other-177b']);
  });

  it('a variant that does not run well here leaves the group for the rest, and the others keep their order', () => {
    const rows = [variant('swift-262k', 262_144, 170), item('swift-1m', { ...SWIFT, file: FILE, context: 1_048_576, fit: 'too-big' }), variant('swift-500k', 512_000, 160)];
    expect(sorted(rows, 'recommended')).toEqual(['swift-500k', 'swift-262k', 'swift-1m']);
  });

  it('rows that name no file are not variants of one another, and the same context ties in the catalog\'s order', () => {
    const rows = [
      item('a', { total: 30, file: '', speed: { decode: 50, prompt: 1 } }),
      item('b', { total: 30, file: '', speed: { decode: 60, prompt: 1 } }),
      item('c', { total: 30, file: '  ', speed: { decode: 50, prompt: 1 } }),
    ];
    expect(sorted(rows, 'recommended')).toEqual(['b', 'a', 'c']);
  });

  it('unmeasured variants are ranked by their tier and then by context', () => {
    const rows = [
      item('swift-262k', { ...SWIFT, speed: undefined, status: 'unmeasured', tier: 'fast', file: FILE, context: 262_144 }),
      item('swift-1m', { ...SWIFT, speed: undefined, status: 'unmeasured', tier: 'fast', file: FILE, context: 1_048_576 }),
    ];
    expect(sorted(rows, 'recommended')).toEqual(['swift-1m', 'swift-262k']);
  });
});

describe('the fit order: the verdict group, then the most parameters, then the larger file, then the name', () => {
  it('inside the GPU group the 80B-A6B comes before the 27B, whatever the catalog\'s order', () => {
    const rows = [item('dense-27b', { active: 27 }), item('moe-80b-a6b', { total: 80, active: 6 }), item('small-7b', { total: 7 })];
    expect(sorted(rows, 'fit')).toEqual(['moe-80b-a6b', 'dense-27b', 'small-7b']);
  });

  it('a larger model in system memory stays behind a smaller one on the GPU', () => {
    const rows = [item('big-on-memory', { total: 177, fit: 'system' }), item('small-on-gpu', { total: 4, fit: 'gpu' })];
    expect(sorted(rows, 'fit')).toEqual(['small-on-gpu', 'big-on-memory']);
  });

  it('the running model is first of all, then the groups as they stand', () => {
    const rows = [
      item('gpu-27b', { total: 27 }),
      item('stuck-400b', { total: 400, fit: 'too-big' }),
      item('system-177b', { total: 177, fit: 'system' }),
      item('running-4b', { total: 4, live: true, fit: 'system' }),
      item('missing-70b', { total: 70, fit: 'not-here' }),
    ];
    expect(sorted(rows, 'fit')).toEqual(['running-4b', 'gpu-27b', 'system-177b', 'missing-70b', 'stuck-400b']);
  });

  it('equal parameters: the larger file first; equal files: the name, in the language of the page', () => {
    const rows = [
      item('zeta', { total: 27, bytes: 17 * 1024 ** 3 }),
      item('alpha-small-file', { total: 27, bytes: 15 * 1024 ** 3 }),
      item('mid', { total: 27, bytes: 20 * 1024 ** 3 }),
      item('beta', { total: 27, bytes: 17 * 1024 ** 3 }),
      item('nobytes', { total: 27, bytes: null }),
    ];
    expect(sorted(rows, 'fit')).toEqual(['mid', 'beta', 'zeta', 'alpha-small-file', 'nobytes']);
  });

  it('a row with no parameters at all is the smallest of its group, and the rest of the order is by size and name', () => {
    const rows = [item('b-none', { bytes: 30 * 1024 ** 3 }), item('a-none', { bytes: 30 * 1024 ** 3 }), item('tiny', { total: 1 })];
    expect(sorted(rows, 'fit')).toEqual(['tiny', 'a-none', 'b-none']);
  });
});

describe('the speed orders put the measured average first, fastest to slowest', () => {
  const rows = (): readonly ModelItem[] => [
    item('unmeasured-b', {}),
    item('slow', { speed: { decode: 12.5, prompt: 9_000 } }),
    item('swift', { speed: { decode: 173, prompt: 3_635 } }),
    item('unmeasured-a', {}),
    item('swarm', { speed: { decode: 206, prompt: 8_483 } }),
    item('decode-only', { speed: { decode: 99, prompt: null } }),
  ];

  it('decode: fastest first, the models not measured yet last, by name', () => {
    expect(sorted(rows(), 'decode')).toEqual(['swarm', 'swift', 'decode-only', 'slow', 'unmeasured-a', 'unmeasured-b']);
  });

  it('prompt: its own order, and a model with no prompt figure is not measured for it', () => {
    expect(sorted(rows(), 'prompt')).toEqual(['slow', 'swarm', 'swift', 'decode-only', 'unmeasured-a', 'unmeasured-b']);
  });

  it('equal averages are ordered by name, and a catalog of unmeasured rows is by name', () => {
    const tied = [item('b', { name: 'Bravo', speed: { decode: 50, prompt: 1 } }), item('a', { name: 'Alpha', speed: { decode: 50, prompt: 1 } })];
    expect(sorted(tied, 'decode')).toEqual(['a', 'b']);
    expect(sorted([item('z', { name: 'Zulu' }), item('y', { name: 'Yankee' })], 'prompt')).toEqual(['y', 'z']);
  });

  it('a tier word is no measurement: the catalog\'s estimate does not enter the speed orders', () => {
    const tiered = [item('tier-only', { tier: 'very-fast' }), item('measured-slow', { speed: { decode: 4, prompt: 4 } })];
    expect(sorted(tiered, 'decode')).toEqual(['measured-slow', 'tier-only']);
  });
});

describe('what was measured of a row', () => {
  it('is the averages of the model history, and nothing where the history has none', () => {
    expect(measuredOf(item('a', { speed: { decode: 173, prompt: 3_635, sessions: 26 } }).row)).toEqual({ decode: 173, prompt: 3_635, sessions: 26 });
    expect(measuredOf(item('b', { speed: { decode: 80, prompt: null } }).row)).toEqual({ decode: 80, prompt: null, sessions: 3 });
    expect(measuredOf(item('c', {}).row)).toBeNull();
    expect(measuredOf(item('d', { speed: { decode: null, prompt: null } }).row)).toBeNull();
    expect(measuredOf({ ...item('e', {}).row, performance_history: null })).toBeNull();
  });

  it('a backend that exposes no measurements is not "not measured yet"', () => {
    expect(measurable(item('a', {}).row)).toBe(true);
    expect(measurable(item('b', { status: 'unavailable' }).row)).toBe(false);
  });
});

describe('the quiet line under a model', () => {
  const en = createI18n('en');
  const de = createI18n('de');

  it('says the averages, thousands as the language writes them, and the sessions in the plural', () => {
    const swift = item('swift', { speed: { decode: 173, prompt: 3_635, sessions: 26 } });
    expect(measuredLineOf(swift, en)?.text).toBe('⌀ 173 t/s decode · 3,635 t/s prompt · 26 sessions');
    expect(measuredLineOf(swift, de)?.text).toBe('⌀ 173 t/s Decode · 3.635 t/s Prompt · 26 Sitzungen');
    const three = item('three', { speed: { decode: 128, prompt: 2_048, sessions: 3 } });
    expect(measuredLineOf(three, en)?.text).toBe('⌀ 128 t/s decode · 2,048 t/s prompt · 3 sessions');
    expect(measuredLineOf(three, de)?.text).toBe('⌀ 128 t/s Decode · 2.048 t/s Prompt · 3 Sitzungen');
  });

  it('shows no figure of too little use: fewer than three sessions or 2,000 answer tokens', () => {
    // WIN-119 and the card that said 96 t/s of one answer of 88 tokens: the recommendation's own rule
    // for this PC's use (`pairs::usage`) holds for the card's line as well.
    const once = item('once', { speed: { decode: 96, prompt: 2_048, sessions: 1 } });
    const short = item('short', { speed: { decode: 96, prompt: 2_048, sessions: 5, decodeTokens: 1_999 } });
    for (const thin of [once, short]) {
      expect(measuredLineOf(thin, en)?.text).toBe('Not measured yet');
      expect(measuredLineOf(thin, en, true)).toBeUndefined();
    }
    const measured = { kind: 'measured', tokens_per_second: 117.7, build: '0.1.57', build_differs: false, measured_on: '', vram_mib: null, gpu_count: null, ram_mib: null } as const;
    const referred = { ...once, reference: { speed: measured, basis: 'measured' as const } };
    expect(measuredLineOf(referred, de)?.text).toBe('117,7 Tokens/s · gemessen auf gleicher Hardware');
    expect(measuredLineOf(referred, en, true)?.text).toBe('117.7 tokens/s · measured on the same hardware');
    expect(measuredLineOf(referred, en)?.hint).toContain('at least 3 sessions and 2,000 tokens');
    const estimated = { ...once, reference: { speed: { kind: 'estimated', class: 'fast' } as const, basis: 'estimated' as const } };
    expect(measuredLineOf(estimated, de)?.text).toBe('Schnell · geschätzt');
  });

  it('rounds to whole tokens from ten up and keeps a tenth below, and drops a figure the history lacks', () => {
    expect(measuredLineOf(item('a', { speed: { decode: 8.42, prompt: 172.6, sessions: 4 } }), de)?.text).toBe(
      '⌀ 8,4 t/s Decode · 173 t/s Prompt · 4 Sitzungen',
    );
    expect(measuredLineOf(item('b', { speed: { decode: 61.2, prompt: null, sessions: 3 } }), en)?.text).toBe('⌀ 61 t/s decode · 3 sessions');
  });

  it('says only the decode speed in a sentence in the simple mode, and nothing without it', () => {
    expect(measuredLineOf(item('a', { speed: { decode: 128, prompt: 2_048, sessions: 3 } }), en, true)?.text).toBe('About 128 tokens per second');
    expect(measuredLineOf(item('a', { speed: { decode: 8.42, prompt: 172.6, sessions: 4 } }), de, true)?.brief).toBe('Etwa 8,4 Tokens pro Sekunde');
    expect(measuredLineOf(item('b', {}), en, true)).toBeUndefined();
    expect(measuredLineOf(item('c', { speed: { decode: null, prompt: 3_000, sessions: 2 } }), en, true)).toBeUndefined();
  });

  it('says "not measured yet" for a model nobody measured, and nothing for a card that can have no measurement', () => {
    expect(measuredLineOf(item('a', {}), en)?.text).toBe('Not measured yet');
    expect(measuredLineOf(item('a', {}), en)?.brief).toBe('Not measured yet');
    expect(measuredLineOf(item('a', {}), de)?.text).toBe('Noch nicht gemessen');
    expect(measuredLineOf(item('b', { status: 'unavailable' }), en)).toBeUndefined();
    expect(measuredLineOf(item('c', { archived: true, speed: { decode: 1, prompt: 1 } }), en)).toBeUndefined();
  });

  it('carries a tooltip that says what the average is over', () => {
    expect(measuredLineOf(item('a', {}), en)?.hint).toContain('every session measured on this PC');
    expect(measuredLineOf(item('a', {}), de)?.hint).toContain('auf diesem PC');
  });
});

/** The test runner's process clock (Node's `process.cpuUsage`); the app's types carry no Node globals. */
interface CpuClock {
  cpuUsage(previous?: { readonly user: number; readonly system: number }): { readonly user: number; readonly system: number };
}

describe('a catalog of 150 stays within a frame in every order', () => {
  it('orders 150 rows in each of the eight orders in well under a second of CPU time', () => {
    // CPU time, not the wall clock: the gate runs beside build lanes (see recommended.test.ts).
    const clock = (globalThis as unknown as { process: CpuClock }).process;
    const many = Array.from({ length: 150 }, (_, index) =>
      item(`m${String(index)}`, { total: (index * 7) % 90, file: `f${String(index % 40)}.gguf`, context: 32_768 * (1 + (index % 4)), speed: index % 3 === 0 ? undefined : { decode: index, prompt: index * 10 } }),
    );
    const started = clock.cpuUsage();
    for (const sort of ['recommended', 'fit', 'decode', 'prompt', 'name', 'size', 'newest', 'oldest'] as const) {
      for (let n = 0; n < 5; n += 1) expect(ordered(many, sort, 'en')).toHaveLength(150);
    }
    const used = clock.cpuUsage(started);
    expect((used.user + used.system) / 1000).toBeLessThan(1_000);
  });
});
