import { describe, expect, it } from 'vitest';

import { PAIR_SCENARIOS, fixturePairs, fixturePairsWire, pairScenario, withPairs } from '../fixturePairs';
import { NO_PAIRS, PairRecommendationSchema, SnapshotPairsSchema, type Pair, type PairRecommendation } from '../pairs';
import { loadScenario } from '../fixtureData';
import { differences } from './deepWire';

// The recommendation of a model and an engine is the library's. `wire/pairs.json` is what the
// Rust types write for `pairs` of the product snapshot (src/product/pairs/wire_tests.rs compares it with
// the types and regenerates it), and the fixture writes the same shapes by hand for its scenarios
// (`fixturePairs.ts`). The reader is tolerant and turns a word it does not know into `unknown`, and
// drops a pair that does not read, either of which would hide a word the Rust side renamed. So each
// test requires that nothing that was written reads as `unknown` and that no pair went missing.
//
// The file of the Rust side arrives when phase a merges; until then only the fixture's own wire is read.
// Both are read by the same checks.

const FILES = import.meta.glob<unknown>('../wire/pairs.json', { eager: true, import: 'default' });
const RUST_WIRE = FILES['../wire/pairs.json'];

/** The picture reader of the Swift candidates (`[candidate.projector]`), in bytes: the library counts it in the download, and not in the card's figure (Strata's reader holds nothing between pictures). */
const SWIFT_READER = 907_543_520;

interface Raw {
  readonly lists?: readonly { readonly top: unknown; readonly alternatives?: readonly unknown[]; readonly manual?: readonly unknown[] }[];
}

/** The cases of the Rust file: one recommendation, or a map of named ones. */
function rustCases(): readonly (readonly [string, unknown])[] {
  if (RUST_WIRE === undefined) return [];
  if (typeof RUST_WIRE === 'object' && RUST_WIRE !== null && 'lists' in RUST_WIRE) return [['pairs', RUST_WIRE]];
  return Object.entries(RUST_WIRE as Record<string, unknown>);
}

function pairsOf(read: PairRecommendation): readonly Pair[] {
  return read.lists.flatMap((list) => [...(list.top === null ? [] : [list.top]), ...list.alternatives, ...list.manual]);
}

/** What the reader turned into "unknown" or dropped, as a list of where; empty when nothing was lost. */
function lost(name: string, raw: unknown): string[] {
  const read = PairRecommendationSchema.parse(raw);
  const found: string[] = [];
  const written = (raw as Raw).lists ?? [];
  if (read.basis === 'unknown') found.push(`${name}: basis`);
  if (read.lists.length !== written.length) found.push(`${name}: a list was dropped`);
  read.lists.forEach((list, index) => {
    const at = `${name}/${list.purpose}`;
    const source = written[index];
    if (list.purpose === 'unknown') found.push(`${at}: purpose`);
    if (source?.top != null && list.top === null) found.push(`${at}: the top was dropped`);
    if ((source?.alternatives?.length ?? 0) !== list.alternatives.length) found.push(`${at}: an alternative was dropped`);
    if ((source?.manual?.length ?? 0) !== list.manual.length) found.push(`${at}: a manual pair was dropped`);
    if (list.nothing?.because === 'unknown') found.push(`${at}: nothing`);
  });
  if (read.machine?.judged_on.kind === 'processor' && read.machine.judged_on.because === 'unknown') found.push(`${name}: judged on`);
  for (const pair of pairsOf(read)) {
    const at = `${name}/${pair.id}`;
    if (pair.role === 'unknown') found.push(`${at}: role`);
    if (pair.quality === 'unknown') found.push(`${at}: quality`);
    if (pair.engine_route.kind === 'unknown') found.push(`${at}: engine route`);
    if (pair.setup.kind === 'unknown') found.push(`${at}: setup`);
    if (pair.setup.kind === 'manual' && pair.setup.because === 'unknown') found.push(`${at}: why by hand`);
    if (pair.lead === 'unknown') found.push(`${at}: lead`);
    if (pair.basis === 'unknown') found.push(`${at}: basis of the pick`);
    if (pair.purposes.includes('unknown')) found.push(`${at}: purposes`);
    if (pair.placement?.kind === 'unknown') found.push(`${at}: placement`);
    if (pair.speed?.kind === 'unknown') found.push(`${at}: speed`);
    if (pair.speed?.kind === 'estimated' && pair.speed.class === 'unknown') found.push(`${at}: speed class`);
  }
  return found;
}

describe('what the shell writes for the pairs', () => {
  it('reads every case of the Rust file with no word turning into "unknown" and no pair going missing', () => {
    for (const [name, raw] of rustCases()) expect(lost(name, raw), name).toEqual([]);
  });

  it('reads every scenario of the fixture the same way', () => {
    expect(PAIR_SCENARIOS.length).toBe(10);
    for (const name of PAIR_SCENARIOS) expect(lost(name, fixturePairsWire(name)), name).toEqual([]);
  });
});

// --- every key and every value -------------------------------------------------------------------------
//
// A word that goes missing is caught above; a number or a key that is renamed is not, because a tolerant
// reader gives a missing number the value 0 or null and still passes. So every case of the Rust file is
// read and compared with what the Rust types wrote, key by key and value by value: a key renamed on
// either side fails here.

/** Keys that Rust leaves out of the document when empty (`skip_serializing_if`), which the reader gives a default. */
const LEFT_OUT_WHEN_EMPTY = new Set(['lead', 'lowered_from', 'nothing', 'skipped', 'build_differs', 'gpu_layers', 'cautions', 'vision', 'cost']);

describe('every key and every value the shell writes for the pairs', () => {
  it('arrives unchanged through the reader', () => {
    expect(rustCases().length).toBeGreaterThanOrEqual(14);
    for (const [name, raw] of rustCases()) {
      const found: string[] = [];
      differences(name, raw, PairRecommendationSchema.parse(raw), found, LEFT_OUT_WHEN_EMPTY);
      expect(found, name).toEqual([]);
    }
  });

  it('is the same for the fixture, so that its own wire is spelled as the Rust types spell it', () => {
    for (const name of PAIR_SCENARIOS) {
      const found: string[] = [];
      const raw = fixturePairsWire(name);
      differences(name, raw, PairRecommendationSchema.parse(raw), found, LEFT_OUT_WHEN_EMPTY);
      expect(found, name).toEqual([]);
    }
  });

  it('puts no 1 MiB between the figures of the fixture and the library for the machines they share', () => {
    const rust = new Map<string, unknown>(rustCases());
    const shared: readonly (readonly [string, string])[] = [
      ['card32', 'card24'],
      ['nocard', 'nocard_16'],
    ];
    const figures = (read: PairRecommendation) =>
      read.lists.map((list) => [list.purpose, [list.top, ...list.alternatives].map((pair) => pair && [pair.id, pair.role, pair.placement, pair.speed, pair.needs_card_mib, pair.needs_ram_mib, pair.download_seconds])]);
    const nocard = rust.get('nocard_16');
    expect(nocard, 'nocard_16').toBeDefined();
    expect(figures(fixturePairs('nocard')), 'nocard').toEqual(figures(PairRecommendationSchema.parse(nocard)));
    // The demo PC is no case of the Rust file (a 32 GB card with 94 GiB); the pairs it shares with the 24 GB case
    // (llama.cpp's, on the card) have the same placement, needs and download time there, whatever their role is.
    const written = rust.get(shared[0]?.[1] ?? '');
    expect(written, 'card24').toBeDefined();
    const same = (read: PairRecommendation) =>
      Object.fromEntries(
        read.lists.flatMap((list) =>
          [list.top, ...list.alternatives, ...(list.by_engine ?? []).flatMap((group) => [group.top, ...group.alternatives])].flatMap((pair) =>
            pair === null ? [] : [[list.purpose + '/' + pair.id, [pair.placement, pair.needs_card_mib, pair.needs_ram_mib, pair.download_seconds]]],
          ),
        ),
      );
    const library = same(PairRecommendationSchema.parse(written));
    const mine = same(fixturePairs('card32'));
    const both = Object.keys(mine).filter((key) => key in library);
    expect(both).toEqual(expect.arrayContaining([
      'general/gpt-oss-20b', 'coding/gpt-oss-20b',
      'general/qwen3.6-35b-a3b-iq4-xs', 'coding/qwen3.6-35b-a3b-iq4-xs',
    ]));
    for (const key of both) expect(mine[key], key).toEqual(library[key]);
  });
});

describe('the lists of the fixture', () => {
  it('has a top and three alternatives for each purpose on the 32 GB card, the roles in the order of the design', () => {
    const { lists } = fixturePairs('card32');
    expect(lists.map((list) => list.purpose)).toEqual(['general', 'coding']);
    const [general, coding] = lists;
    expect(general?.top).toMatchObject({ id: 'strata-swift-1-5-iq3-s', role: 'recommended', lead: 'best_balance', backend: 'strata', basis: 'measured' });
    expect(general?.alternatives.map((pair) => [pair.id, pair.role])).toEqual([
      ['qwen3.6-35b-a3b-iq4-xs', 'faster'],
      ['gpt-oss-20b', 'smaller_download'],
      ['mistral-small-3.2-24b', 'also_good'],
    ]);
    expect(coding?.top?.id).toBe('strata-swift-1-5-iq3-s');
    expect(coding?.alternatives.map((pair) => pair.id)).toEqual(['qwen3.6-35b-a3b-iq4-xs', 'gpt-oss-20b', 'qwen3.5-9b']);
    expect(general?.left_out).toEqual({ too_big: 0, too_slow: 0, disk_short: 0, engine_unavailable: 0 });
    expect(general?.top?.placement).toMatchObject({ kind: 'experts_in_memory', context: 32768, lowered_from: null, card_mib: 30570, ram_mib: 50373 });
    expect(general?.top?.cautions).toEqual([]);
    expect(general?.by_engine?.map((group) => [group.backend, group.top.id])).toEqual([
      ['strata', 'strata-swift-1-5-iq3-s'],
      ['llama-cpp', 'qwen3.6-35b-a3b-iq4-xs'],
    ]);
  });

  it('works the download time out at the reference line rate', () => {
    const top = fixturePairs('card32').lists[0]?.top;
    // The picture reader of the pair is in the download, beside the model's files.
    expect(top).toMatchObject({ size_bytes: 83743737120, download_bytes: 83743737120 + SWIFT_READER, reference_mbit: 100 });
    expect(top?.download_seconds).toBe(Math.ceil(((83743737120 + SWIFT_READER) * 8) / 100_000_000));
  });

  it('keeps the experts of a large model in system memory on the 8 GB card, and the processor for a PC without a card', () => {
    expect(fixturePairs('card8').lists[0]?.top?.placement).toMatchObject({ kind: 'experts_in_memory', card_mib: 6071, ram_mib: 16745 });
    const nocard = fixturePairs('nocard');
    expect(nocard.machine?.judged_on).toEqual({ kind: 'processor', because: 'no_card' });
    // The picture reader of Qwen3.5 4B (641 MiB) is in the figure of the system memory.
    expect(nocard.lists[0]?.top?.placement).toMatchObject({ kind: 'processor', card_mib: null, ram_mib: 4711 + 641 });
    expect(nocard.lists[0]?.top?.speed).toEqual({ kind: 'estimated', class: 'smooth' });
  });

  it('says why nothing fits, with the figures', () => {
    const [general, coding] = fixturePairs('none').lists;
    expect(general?.top).toBeNull();
    expect(general?.nothing).toEqual({ because: 'too_small', label: 'Qwen3 0.6B', pool: 'system', needs_mib: 2081, have_mib: 1024 });
    expect(coding?.nothing).toMatchObject({ because: 'too_small', label: 'Qwen3.5 4B' });
    const [disk] = fixturePairs('disk').lists;
    expect(disk?.nothing).toMatchObject({ because: 'disk_short', label: 'Qwen3 30B-A3B Instruct 2507' });
    expect(disk?.left_out.disk_short).toBe(9);
  });

  it('carries one measured speed, on another build, and a pair that is set up by hand', () => {
    const measured = fixturePairs('measured');
    expect(measured.basis).toBe('measured');
    expect(measured.lists[0]?.top?.speed).toMatchObject({ kind: 'measured', tokens_per_second: 118.7, build: '0.1.55', build_differs: true, vram_mib: 32607 });
    // The default shows the same measurement on the build that is installed, and the tight commit is a scenario of its own.
    expect(fixturePairs('card32').lists[0]?.top?.speed).toMatchObject({ kind: 'measured', tokens_per_second: 118.7, build: '0.1.57', build_differs: false });
    expect(fixturePairs('strata').lists[0]?.top?.cautions).toEqual([{ kind: 'commit_tight', needs_mib: 78592, free_mib: 75776 }]);
    const strata = fixturePairs('strata');
    expect(strata.lists[0]?.manual[0]).toMatchObject({ role: 'manual_setup', backend: 'strata', placement: null, speed: null, setup: { kind: 'manual', because: 'needs_prepared_model' } });
    expect(strata.lists[0]?.top?.setup).toEqual({ kind: 'one_button' });
  });

  it('gives a pair the basis measured only for a measurement on the rig of the scenario, as the library does (same_rig)', () => {
    for (const name of PAIR_SCENARIOS) {
      const { machine, lists } = fixturePairs(name);
      const pairs = lists.flatMap((list) => [list.top, ...list.alternatives, ...(list.by_engine ?? []).flatMap((entry) => [entry.top, ...entry.alternatives])]);
      for (const pair of pairs) {
        if (pair === null || pair.speed?.kind !== 'measured') continue;
        const { speed } = pair;
        const sameRig =
          machine !== null &&
          machine.cards === (speed.gpu_count ?? 1) &&
          machine.card_mib === speed.vram_mib &&
          (machine.ram_mib ?? 0) * 16 >= (speed.ram_mib ?? Infinity) * 15;
        expect(pair.basis === 'measured', name + ': ' + pair.id).toBe(sameRig);
      }
    }
  });

  it('has nothing at all when the library has no recommendation', () => {
    expect(fixturePairs('off')).toEqual(NO_PAIRS);
  });

  it('is chosen by the address, and card32 is the default (card24 is its old name)', () => {
    expect(pairScenario('')).toBe('card32');
    expect(pairScenario('?pairs=card24')).toBe('card32');
    expect(pairScenario('?pairs=nocard')).toBe('nocard');
    expect(pairScenario('?lang=de&pairs=strata')).toBe('strata');
    expect(pairScenario('?pairs=telepathy')).toBe('card32');
  });

  it('names the registered version of the engine on a PC that has it, and none on one that has not', async () => {
    const ready = await loadScenario('ready');
    const here = withPairs(ready.product, '');
    expect(here.pairs.lists[0]?.top?.engine_installed).toBe('0.1.57');
    expect(here.pairs.lists[0]?.top?.engine_installed).toBe(ready.product.runtimes.find((runtime) => runtime.backend === 'strata')?.version);
    expect(here.pairs.lists[0]?.by_engine?.find((group) => group.backend === 'llama-cpp')?.top.engine_installed).toBe('b12977');
    const empty = await loadScenario('empty');
    expect(withPairs(empty.product, '').pairs.lists[0]?.top?.engine_installed).toBeNull();
  });
});

describe('a producer that says less or more than this build knows', () => {
  it('reads an absent recommendation as an empty one', () => {
    expect(SnapshotPairsSchema.parse(undefined)).toEqual(NO_PAIRS);
    expect(SnapshotPairsSchema.parse(null)).toEqual(NO_PAIRS);
    expect(NO_PAIRS.lists).toEqual([]);
  });

  it('drops a pair that does not read instead of failing the whole recommendation', () => {
    const read = PairRecommendationSchema.parse({
      basis: 'estimated',
      lists: [
        {
          purpose: 'general',
          top: { id: 'a', label: 'A', role: 'recommended', setup: { kind: 'one_button' } },
          alternatives: [{ label: 'no id' }, 'not a pair', { id: 'b', label: 'B', role: 'faster', placement: 'nowhere', speed: 7 }],
        },
        'not a list',
      ],
    });
    expect(read.lists).toHaveLength(1);
    expect(read.lists[0]?.top?.id).toBe('a');
    expect(read.lists[0]?.alternatives.map((pair) => pair.id)).toEqual(['b']);
    // A part that does not read is an absent part, not an error.
    expect(read.lists[0]?.alternatives[0]).toMatchObject({ placement: null, speed: null, download_bytes: 0, reference_mbit: 100 });
  });

  it('reads a word it does not know as "unknown" and keeps the rest', () => {
    const read = PairRecommendationSchema.parse({
      basis: 'telepathy',
      machine: { judged_on: { kind: 'oracle' }, card_mib: 24576 },
      lists: [
        {
          purpose: 'poetry',
          top: { id: 'a', role: 'wizard', quality: 'divine', engine_route: { kind: 'teleport' }, setup: { kind: 'magic' }, speed: { kind: 'estimated', class: 'warp' } },
          nothing: { because: 'weather' },
        },
      ],
    });
    expect(read.basis).toBe('unknown');
    expect(read.machine).toMatchObject({ judged_on: { kind: 'unknown' }, card_mib: 24576, cards: 0 });
    expect(read.lists[0]?.purpose).toBe('unknown');
    expect(read.lists[0]?.top).toMatchObject({ role: 'unknown', quality: 'unknown', engine_route: { kind: 'unknown' }, setup: { kind: 'unknown' }, speed: { kind: 'estimated', class: 'unknown' } });
    expect(read.lists[0]?.nothing).toEqual({ because: 'unknown' });
  });

  it('reads the cautions of a pair, none when absent, and leaves out a kind it does not know', () => {
    const read = (cautions?: unknown) => PairRecommendationSchema.parse({ lists: [{ purpose: 'general', top: { id: 'a', ...(cautions === undefined ? {} : { cautions }) } }] }).lists[0]?.top?.cautions;
    const tight = { kind: 'commit_tight', needs_mib: 78592, free_mib: 75520 };
    expect(read([tight])).toEqual([tight]);
    expect(read()).toEqual([]);
    expect(read([{ kind: 'from_the_future', x: 1 }, tight])).toEqual([tight]);
  });

  it('reads a measured speed without its figure as no speed', () => {
    const read = PairRecommendationSchema.parse({ lists: [{ purpose: 'general', top: { id: 'a', speed: { kind: 'measured', build: 'b1' } } }] });
    expect(read.lists[0]?.top?.speed).toEqual({ kind: 'unknown' });
  });
});
