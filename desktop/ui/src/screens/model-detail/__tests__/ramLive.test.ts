import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../../api/fixtureData';
import type { ProfilePreview } from '../../../api/preview';
import { INITIAL_STATE, reduce } from '../../../app/store';
import { NBSP, createI18n } from '../../../i18n';
import { verdictWords } from '../EstimateRail';
import { KNOB } from '../knobs';
import { cardRailOf, planOf, railOf, ramBaseOf, ramOf, ramShortOf, type RailContext, type RailPlan } from '../rail';
import { movesWithMemory } from '../shown';
import { ramNowOf } from '../useRam';
import { previewOf } from './reachFixtures';

// The host's memory in use moves at every poll of a live daemon. The model page does not read it:
// the rail it hands its sections has the card's figures (`cardRailOf`) and the part of the host's
// memory that does not move (`ramBaseOf`), and the panel that draws the host's memory reads the use
// itself (`useRam`) and works the figures out with `ramOf`. These tests hold the split to what
// `railOf` says of the same inputs, so that every figure and sentence is what it was.

const GIB = 1024;
const TOTAL = 92 * GIB;
const RESERVE = 4_710;

function previewWithHost(): ProfilePreview {
  const base = previewOf('strata');
  return {
    ...base,
    estimate: { ...base.estimate, total_mib: null },
    verdict: { state: 'unknown' },
    gpu: { total_mib: 32_607, free_mib: 31_700, held_by_model_mib: null },
    ram: { total_mib: TOTAL, free_mib: TOTAL - 30_000, reserve_mib: RESERVE },
  };
}

const PLAN: RailPlan = { cardMib: Math.round(29.9 * GIB), ramMib: Math.round(61.7 * GIB), verdict: 'gpu' };

/** Every way the host's memory can be told to the rail: unread, read, with the model running or not, with a served need or not. */
const CONTEXTS: readonly { readonly name: string; readonly context: RailContext }[] = [
  { name: 'no host read, nothing runs', context: { plan: null, card: null, ramModelMib: 0 } },
  { name: 'no host read, a served need', context: { plan: PLAN, card: null, ramModelMib: 0, staging: true } },
  { name: 'the host read, another model runs', context: { plan: PLAN, card: null, ramModelMib: 8_232, ramOwn: false, host: { totalMib: TOTAL, usedMib: 29_000 } } },
  { name: 'the host read, this model runs', context: { plan: PLAN, card: { usedMib: 20_768, modelMib: 18_768 }, ramModelMib: 25_000, ramOwn: true, host: { totalMib: TOTAL, usedMib: 37_478 } } },
  { name: 'the host read, its use below the model share', context: { plan: null, card: null, ramModelMib: 25_000, ramOwn: true, host: { totalMib: TOTAL, usedMib: 12_000 } } },
  { name: 'the host read, none of the model in memory', context: { plan: PLAN, card: null, ramModelMib: 0, ramOwn: true, host: { totalMib: TOTAL, usedMib: 61_000 } } },
];

describe('the rail split into the card and the host', () => {
  it.each(CONTEXTS)('says what the whole rail says: $name', ({ context }) => {
    const preview = previewWithHost();
    const whole = railOf(preview, context);

    const { ram, ...card } = whole;

    expect(cardRailOf(preview, context)).toEqual(card);
    const base = ramBaseOf(preview, context.plan, context.ramOwn === true, context.host?.totalMib ?? null);
    expect(ramOf(base, { hostUsedMib: context.host?.usedMib ?? null, modelMib: context.ramModelMib })).toEqual(ram);
  });

  it('does not depend on the host at all: the card figures are the same whatever the host uses', () => {
    const preview = previewWithHost();
    const at = (usedMib: number): RailContext => ({ plan: PLAN, card: null, ramModelMib: 0, staging: true, host: { totalMib: TOTAL, usedMib } });

    const { ram: quiet, ...cardQuiet } = railOf(preview, at(10_000));
    const { ram: busy, ...cardBusy } = railOf(preview, at(60_000));

    expect(cardBusy).toEqual(cardQuiet);
    expect(busy.otherMib).not.toBe(quiet.otherMib);
    expect(Object.keys(cardRailOf(preview, { plan: PLAN, card: null, staging: true }))).not.toContain('ram');
  });

  it('follows the host as it moves, from one base', () => {
    const preview = previewWithHost();
    const base = ramBaseOf(preview, PLAN, false, TOTAL);

    const before = ramOf(base, { hostUsedMib: 29_000, modelMib: 0 });
    const after = ramOf(base, { hostUsedMib: 29_064, modelMib: 0 });

    expect(after.otherMib - before.otherMib).toBe(64);
    expect(after.totalMib).toBe(before.totalMib);
    expect(after.modelMib).toBe(before.modelMib);
    expect(after.reserveMib).toBe(RESERVE);
  });

  it('reads the preview as the host while the dashboard has none, and takes the dashboard as soon as both figures are there', () => {
    const preview = previewWithHost();

    const unread = ramOf(ramBaseOf(preview, null, false, null), { hostUsedMib: null, modelMib: 0 });
    expect(unread).toEqual({ totalMib: TOTAL, modelMib: 0, otherMib: 30_000, reserveMib: RESERVE });
    // The total without the use, or the use without the total, is no read: the preview's figures stand.
    expect(ramOf(ramBaseOf(preview, null, false, TOTAL + 1), { hostUsedMib: null, modelMib: 0 })).toEqual(unread);
    expect(ramOf(ramBaseOf(preview, null, false, null), { hostUsedMib: 5, modelMib: 0 })).toEqual(unread);
    expect(ramOf(ramBaseOf(preview, null, false, TOTAL + 1), { hostUsedMib: 5, modelMib: 0 })).toEqual({ totalMib: TOTAL + 1, modelMib: 0, otherMib: 5, reserveMib: RESERVE });
  });
});

describe('whether the host is short of memory, as the host moves', () => {
  const en = createI18n('en');
  const words = (text: string | null): string | null => text?.replaceAll(NBSP, ' ') ?? null;

  it('holds only while the programs running now leave less than the reserve, and its figures follow the host', () => {
    const preview = previewWithHost();
    const base = ramBaseOf(preview, PLAN, false, TOTAL);

    const roomy = ramShortOf(PLAN, ramOf(base, { hostUsedMib: 20_000, modelMib: 0 }));
    const short = ramShortOf(PLAN, ramOf(base, { hostUsedMib: 30_100, modelMib: 0 }));
    const shorter = ramShortOf(PLAN, ramOf(base, { hostUsedMib: 30_200, modelMib: 0 }));

    expect(roomy).toBeNull();
    expect(short).not.toBeNull();
    expect((short?.freeMib ?? 0) - (shorter?.freeMib ?? 0)).toBe(100);
    expect(short?.needMib).toBe(PLAN.ramMib);
  });

  it('says the same words as the whole rail does, for the host it reads', () => {
    const preview = previewWithHost();
    const context: RailContext = { plan: PLAN, card: null, ramModelMib: 0, staging: true, host: { totalMib: TOTAL, usedMib: 30_100 } };

    const said = verdictWords(railOf(preview, context), en);

    expect(said.statement).toBe('Not enough free now');
    expect(words(said.meta)).toContain('needs 61.7 GB of system memory');
  });

  it('reads the served need of a placed row the way the rail does', async () => {
    const windows = await loadScenario('windows');
    const swift = windows.dashboard?.models.models.find((candidate) => candidate.key === 'strata-swift-1-5-iq3-s');
    if (swift === undefined || windows.preview === null) throw new Error('the windows scenario has no Swift row');
    const plan = planOf(swift);

    const base = ramBaseOf(windows.preview, plan, true, 95_846);

    expect(ramOf(base, { hostUsedMib: 37_478, modelMib: 25_000 })).toEqual({ totalMib: 95_846, modelMib: 25_000, otherMib: 12_478, reserveMib: 4_793 });
  });
});

describe('what the panel reads of the dashboard', () => {
  it('takes the host in use and what the running model holds of system memory, from the same dashboard the sidebar reads', async () => {
    const scenario = await loadScenario('windows');
    if (scenario.dashboard === null) throw new Error('the windows scenario has no dashboard');
    const state = reduce(INITIAL_STATE, { kind: 'dashboard', dashboard: scenario.dashboard });

    const now = ramNowOf(state);

    expect(now.hostUsedMib).toBe(scenario.dashboard.host?.memory_used_mib ?? null);
    expect(now.modelMib).toBeGreaterThan(0);
  });

  it('has nothing before the first dashboard', () => {
    expect(ramNowOf(INITIAL_STATE)).toEqual({ hostUsedMib: null, modelMib: 0 });
  });
});

describe('the knobs that move when the memory is asked about again', () => {
  it('are the memory, what goes with an extension of it and the figures that follow it', () => {
    for (const name of [KNOB.context, KNOB.residentWindow, KNOB.answerLimit, KNOB.ropeScaling, 'rope.scale', KNOB.ropeOriginal]) {
      expect(movesWithMemory(name)).toBe(true);
    }
  });

  it('are none of the rows of the typed profile', () => {
    for (const name of [KNOB.placementMode, KNOB.kv, KNOB.kvK, KNOB.kvV, KNOB.speculativeMode, KNOB.speculativeDepth, KNOB.reasoningMode, KNOB.reasoningBudget, KNOB.vision]) {
      expect(movesWithMemory(name)).toBe(false);
    }
  });
});
