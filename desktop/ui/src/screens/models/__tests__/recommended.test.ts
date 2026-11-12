import { describe, expect, it } from 'vitest';

import type { ModelRow } from '../../../api';
import { loadScenario } from '../../../api/fixtureData';
import { liveStateOf } from '../../../app/liveState';
import type { FitKind } from '../fit';
import { buildItems, type ModelItem } from '../items';
import { ordered, SORTS } from '../list';
import { parametersOf, recommendedKeyOf, runsWell, speedOf, SMOOTH_TPS } from '../recommended';

// The "Recommended" order (Empfohlen): first the models that run well on this PC — the card's verdict
// is `gpu` or `system_memory` and the decode reaches 15 tokens per second, measured here or, with no
// measurement, the tier the catalog names — and within them the model with the most TOTAL parameters
// first (the GGUF header's figure, else the catalog's active parameters), ties by the faster speed.
// The rest keeps the order "fit" gives (`orders.test.ts` holds the rules of the variants of one file
// and of the fit order itself).

/** The test runner's process clock (Node's `process.cpuUsage`); the app's types carry no Node globals. */
interface CpuClock {
  cpuUsage(previous?: { readonly user: number; readonly system: number }): { readonly user: number; readonly system: number };
}

async function itemsOf(scenario: Parameters<typeof loadScenario>[0]): Promise<readonly ModelItem[]> {
  const loaded = await loadScenario(scenario);
  if (loaded.dashboard === null) throw new Error('this scenario has a dashboard');
  const live = liveStateOf({ connection: loaded.connection, dashboard: loaded.dashboard, product: loaded.product });
  return buildItems({ dashboard: loaded.dashboard, product: loaded.product, live });
}

/** The measured decode of a row, as the model history of this row serves it. */
function measured(decodeTps: number): ModelRow['performance_history'] {
  return {
    model: 'x',
    electricity_rate: null,
    status: 'measured',
    profile: null,
    history: {
      prompt_tps: 900,
      decode_tps: decodeTps,
      prompt_tokens: 9000,
      decode_tokens: 2_000,
      prompt_seconds: 10,
      decode_seconds: 20,
      sessions: 3,
      last_used_ms: null,
    },
    peak_vram_mib: null,
    other_profiles: 0,
    error: null,
  };
}

/**
 * One model of the list: `base` with only the figures the case is about. `parameters` are the
 * catalog's active parameters; `total` the total the daemon read of the file's header (the base row
 * carries one of its own, so a case that does not state it has none).
 */
function model(
  base: ModelItem,
  key: string,
  figure: {
    readonly fit: FitKind;
    readonly parameters?: number | null;
    readonly total?: number | null;
    readonly tier?: string;
    readonly decode?: number | null;
  },
): ModelItem {
  const row = {
    ...base.row,
    key,
    display_name: key,
    active_parameters_b: figure.parameters ?? null,
    total_parameters_b: figure.total ?? null,
    speed_tier: figure.tier ?? 'unknown',
    performance_history: figure.decode === undefined || figure.decode === null ? null : measured(figure.decode),
  };
  // A model of the ordinary list: not the one that runs, not one being downloaded, not archived — the
  // order reads the verdict and the speed alone.
  return {
    ...base,
    key,
    name: key,
    row,
    haystack: key,
    live: null,
    approval: false,
    download: null,
    archived: false,
    group: 'ready',
    fit: { ...base.fit, kind: figure.fit },
  };
}

/** A row of the ready scenario, shaped into the case's model. */
async function caseModel(scenario: Parameters<typeof loadScenario>[0], key: string, figure: Parameters<typeof model>[2]): Promise<ModelItem> {
  const items = await itemsOf(scenario);
  const base = items.find((item) => item.key === 'aster-35b-a3b');
  if (base === undefined) throw new Error('the ready scenario has aster-35b-a3b');
  return model(base, key, figure);
}

const keys = (items: readonly ModelItem[]): readonly string[] => items.map((item) => item.key);

describe('the speed of a row', () => {
  it('a measurement of this row answers for it, and without one the catalog\'s tier stands', async () => {
    const base = await caseModel('ready', 'one', { fit: 'gpu' });
    expect(speedOf(model(base, 'fast-measured', { fit: 'gpu', decode: 40 }).row)).toEqual({ source: 'measured', tps: 40 });
    expect(speedOf(model(base, 'slow-measured', { fit: 'gpu', decode: 8 }).row)).toEqual({ source: 'measured', tps: 8 });
    // No measurement: the tier the catalog names. The floor of its band, never a invented figure that
    // a person could read as a measurement.
    expect(speedOf(model(base, 'estimated', { fit: 'gpu', tier: 'fast' }).row)).toEqual({ source: 'estimated', tps: 15 });
    expect(speedOf(model(base, 'no-word', { fit: 'gpu' }).row)).toEqual({ source: 'estimated', tps: 0 });
  });

  it('a row runs well at 15 tokens per second and not below it, and only on the two verdicts of the cards', async () => {
    const base = await caseModel('ready', 'one', { fit: 'gpu' });
    expect(SMOOTH_TPS).toBe(15);
    expect(runsWell(model(base, 'at-the-bar', { fit: 'gpu', decode: 15 }))).toBe(true);
    expect(runsWell(model(base, 'below', { fit: 'system', decode: 14.9 }))).toBe(false);
    // The verdict the card shows decides: `gpu` and `system_memory` run, and `does_not_fit` and
    // `unknown` — and the cards' own words for a file that is not here — do not, at any speed.
    expect(runsWell(model(base, 'big-does-not-fit', { fit: 'too-big', parameters: 47, decode: 100 }))).toBe(false);
    expect(runsWell(model(base, 'unknown-verdict', { fit: 'unknown', parameters: 47, decode: 100 }))).toBe(false);
    expect(runsWell(model(base, 'not-here', { fit: 'not-here', parameters: 47, decode: 100 }))).toBe(false);
    expect(runsWell(model(base, 'engine-missing', { fit: 'engine-missing', parameters: 47, decode: 100 }))).toBe(false);
    expect(runsWell(model(base, 'remote', { fit: 'remote', parameters: 47, decode: 100 }))).toBe(false);
  });

  it('a row\'s parameters are the total the header states; without it the catalog\'s active parameters; without either, none', async () => {
    const base = await caseModel('ready', 'one', { fit: 'gpu' });
    expect(parametersOf(model(base, 'dense-no-word', { fit: 'gpu' }).row)).toBe(0);
    expect(parametersOf(model(base, 'moe-27', { fit: 'gpu', parameters: 27 }).row)).toBe(27);
    // A mixture of experts: the header's total (177 billion), not the 6 a token reads.
    expect(parametersOf(model(base, 'swift', { fit: 'gpu', parameters: 6, total: 176.9 }).row)).toBe(176.9);
  });
});

describe('the recommended order', () => {
  it('the big MoE that runs on the GPU and system memory at 40 tokens per second stands above the small model on the GPU at 120', async () => {
    const items = [
      await caseModel('ready', 'small-on-gpu', { fit: 'gpu', parameters: 3, decode: 120 }),
      await caseModel('ready', 'big-moe', { fit: 'system', parameters: 47, decode: 40 }),
    ];
    expect(keys(ordered(items, 'recommended', 'en'))).toEqual(['big-moe', 'small-on-gpu']);
  });

  it('the big model that only reaches 8 tokens per second is not recommended, and keeps its place in the fit order', async () => {
    const items = [
      await caseModel('ready', 'big-slow', { fit: 'gpu', parameters: 47, decode: 8 }),
      await caseModel('ready', 'small-quick', { fit: 'gpu', parameters: 3, decode: 120 }),
      await caseModel('ready', 'stuck', { fit: 'not-here', parameters: 60, decode: 90 }),
    ];
    expect(keys(ordered(items, 'recommended', 'en'))).toEqual(['small-quick', 'big-slow', 'stuck']);
  });

  it('a row with no parameters is the smallest of the group, and a tie keeps the catalog\'s order', async () => {
    const items = [
      await caseModel('ready', 'no-parameters-a', { fit: 'gpu', decode: 30 }),
      await caseModel('ready', 'dense-27b', { fit: 'gpu', parameters: 27, decode: 30 }),
      await caseModel('ready', 'no-parameters-b', { fit: 'gpu', decode: 30 }),
    ];
    expect(keys(ordered(items, 'recommended', 'en'))).toEqual(['dense-27b', 'no-parameters-a', 'no-parameters-b']);
  });

  it('without a measurement the tier the catalog names answers: a fast tier runs here, a medium tier does not', async () => {
    const items = [
      await caseModel('ready', 'medium-tier', { fit: 'gpu', parameters: 40, tier: 'medium' }),
      await caseModel('ready', 'fast-tier', { fit: 'system', parameters: 12, tier: 'fast' }),
      await caseModel('ready', 'very-fast-tier', { fit: 'system', parameters: 12, tier: 'very-fast' }),
    ];
    // 12B on a `very-fast` tier before 12B on a `fast` tier (the tie is the faster speed), both above
    // the 40B whose tier only reads `medium`: it is not known to run smoothly here.
    expect(keys(ordered(items, 'recommended', 'en'))).toEqual(['very-fast-tier', 'fast-tier', 'medium-tier']);
  });

  it('a measured figure is compared as a figure: it outranks an estimate of the same parameters', async () => {
    const items = [
      await caseModel('ready', 'estimated-very-fast', { fit: 'gpu', parameters: 27, tier: 'very-fast' }),
      await caseModel('ready', 'measured-20', { fit: 'gpu', parameters: 27, decode: 20 }),
    ];
    expect(keys(ordered(items, 'recommended', 'en'))).toEqual(['estimated-very-fast', 'measured-20']);
  });

  it('the rest keeps the order the fit sort gives today', async () => {
    const items = [
      await caseModel('ready', 'too-big', { fit: 'too-big', parameters: 90, decode: 100 }),
      await caseModel('ready', 'engine-missing', { fit: 'engine-missing', parameters: 80, decode: 100 }),
      await caseModel('ready', 'not-here', { fit: 'not-here', parameters: 70, decode: 100 }),
      await caseModel('ready', 'unknown-verdict', { fit: 'unknown', parameters: 60, decode: 100 }),
      await caseModel('ready', 'system-slow', { fit: 'system', parameters: 50, decode: 9 }),
      await caseModel('ready', 'gpu-slow', { fit: 'gpu', parameters: 40, decode: 9 }),
    ];
    expect(keys(ordered(items, 'recommended', 'en'))).toEqual([
      'gpu-slow',
      'system-slow',
      'unknown-verdict',
      'not-here',
      'engine-missing',
      'too-big',
    ]);
  });

  it('the ready scenario: the model that runs well here leads, and the eight others keep the fit order', async () => {
    const items = await itemsOf('ready');
    // Only aster runs well here: the card's verdict is `gpu` and its model history measured 128
    // tokens per second. The two rows in system memory answer `medium`, which is not the 15 tokens
    // per second this order asks for. Halo fits the card too, with no measured speed, so it follows
    // aster; the FreeToken row that moves weights and the download have no verdict at all. The two
    // in system memory stand by their total parameters (Ember 235, Dune Scout 109).
    expect(keys(ordered(items, 'recommended', 'en'))).toEqual([
      'strata-swift-1-5-iq3-s',
      'aster-35b-a3b',
      'halo-e4b',
      'ember-flash',
      'dune-scout-17b',
      'borealis-27b',
      'gale-code-24b',
      'cinder-27b-awq',
      'fjord-120b',
    ]);
  });

  it('the key of a row is its group, its parameters, its file, its context and its speed', async () => {
    const base = await caseModel('ready', 'one', { fit: 'gpu' });
    const file = base.row.file;
    expect(recommendedKeyOf(model(base, 'runs', { fit: 'system', parameters: 47, decode: 40 }))).toEqual({
      runs: true,
      parameters: 47,
      file,
      context: base.row.context,
      tps: 40,
    });
    expect(recommendedKeyOf(model(base, 'stuck', { fit: 'too-big', parameters: 6, total: 177, decode: 40 }))).toEqual({
      runs: false,
      parameters: 177,
      file,
      context: base.row.context,
      tps: 40,
    });
  });

  it('a catalog of 150 is ordered by the recommended rule in a few milliseconds', async () => {
    // CPU time, not the wall clock: the gate runs beside build lanes, and a loaded machine stretches
    // the wall clock of the same work.
    const clock = (globalThis as unknown as { process: CpuClock }).process;
    const started = clock.cpuUsage();
    const items = await itemsOf('many-models');
    expect(items).toHaveLength(150);
    for (let n = 0; n < 20; n += 1) ordered(items, 'recommended', 'en');
    const used = clock.cpuUsage(started);
    expect((used.user + used.system) / 1000).toBeLessThan(500);
  });

  it('the menu offers eight orders, and the recommended one is the first', () => {
    expect(SORTS).toEqual(['recommended', 'fit', 'decode', 'prompt', 'name', 'size', 'newest', 'oldest']);
  });
});

describe('a history of too little use', () => {
  it('is no measurement for the card, the speed orders or the recommended order alike', async () => {
    const { measuredOf } = await import('../measured');
    const enough = measured(40);
    if (enough?.history == null) throw new Error('a history');
    const row = (history: typeof enough.history) => ({ performance_history: { ...enough, history } }) as unknown as ModelRow;
    expect(measuredOf(row(enough.history))?.decode).toBe(40);
    expect(measuredOf(row({ ...enough.history, decode_tokens: 1_999 }))).toBeNull();
    expect(measuredOf(row({ ...enough.history, sessions: 2 }))).toBeNull();
  });
});
