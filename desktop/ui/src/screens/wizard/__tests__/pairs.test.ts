import { describe, expect, it } from 'vitest';

import { fixturePairs } from '../../../api/fixturePairs';
import { NO_PAIRS, type Pair, type PurposeList } from '../../../api/pairs';
import { barOf, choicesOf, chosenPair, engineGroupsOf, engineOffers, hasTopPair, initialChoice, listOf, pairsOfEngine, primaryOf, requestOf, usesProcessor, wantsPlan } from '../pairs';

// What the recommendation step does with the library's lists. The lists come from the fixture,
// which writes them the way the Rust types do (api/__tests__/pairsWire.test.ts reads them back).

const snapshot = (name: Parameters<typeof fixturePairs>[0]) => ({ pairs: fixturePairs(name) });

function pairOf(list: PurposeList, id: string): Pair {
  const found = choicesOf(list).find((pair) => pair.id === id);
  if (found === undefined) throw new Error(`no ${id} in the list`);
  return found;
}

describe('the list of a purpose', () => {
  it('is the library\'s list for that purpose, with the top first', () => {
    const general = listOf(snapshot('card32'), 'general');
    const coding = listOf(snapshot('card32'), 'coding');
    expect(general.top?.id).toBe('strata-swift-1-5-iq3-s');
    expect(coding.top?.id).toBe('strata-swift-1-5-iq3-s');
    expect(choicesOf(general).map((pair) => pair.id)).toEqual(['strata-swift-1-5-iq3-s', 'qwen3.6-35b-a3b-iq4-xs', 'gpt-oss-20b', 'mistral-small-3.2-24b']);
    expect(choicesOf(general).map((pair) => pair.role)).toEqual(['recommended', 'faster', 'smaller_download', 'also_good']);
  });

  it('chooses the top at first, and switching the purpose chooses the top of the other list', () => {
    expect(initialChoice(listOf(snapshot('card32'), 'general'))).toBe('strata-swift-1-5-iq3-s');
    expect(initialChoice(listOf(snapshot('card32'), 'coding'))).toBe('strata-swift-1-5-iq3-s');
    expect(initialChoice(listOf(snapshot('none'), 'general'))).toBeNull();
  });

  it('keeps the chosen pair, and falls back to the top for an id the list does not have', () => {
    const list = listOf(snapshot('card32'), 'general');
    expect(chosenPair(list, 'gpt-oss-20b')?.label).toBe('gpt-oss 20B');
    expect(chosenPair(list, null)?.id).toBe('strata-swift-1-5-iq3-s');
    // The coding list has no Mistral Small: an id left over from the other purpose is not chosen there.
    expect(chosenPair(listOf(snapshot('card32'), 'coding'), 'mistral-small-3.2-24b')?.id).toBe('strata-swift-1-5-iq3-s');
    expect(chosenPair(listOf(snapshot('none'), 'general'), 'qwen3.5-4b')).toBeNull();
  });

  it('reads a purpose the library has no list for as one without candidates', () => {
    expect(listOf({ pairs: NO_PAIRS }, 'general')).toMatchObject({ top: null, alternatives: [], manual: [], nothing: { because: 'no_candidates' } });
    expect(listOf(snapshot('off'), 'coding').nothing).toEqual({ because: 'no_candidates' });
  });

  it('says "unknown" for a list with no top that does not say why', () => {
    const bare = { ...listOf(snapshot('card32'), 'general'), top: null, alternatives: [], nothing: null };
    expect(listOf({ pairs: { ...NO_PAIRS, lists: [bare] } }, 'general').nothing).toEqual({ because: 'unknown' });
  });

  it('puts the pair set up by hand beside the list, never in it', () => {
    const list = listOf(snapshot('strata'), 'general');
    expect(list.manual.map((pair) => pair.label)).toEqual(['Example MoE']);
    expect(choicesOf(list).some((pair) => pair.id === 'example-moe-strata')).toBe(false);
  });

  it('has a pair to recommend when either purpose has a top', () => {
    expect(hasTopPair(snapshot('card32'))).toBe(true);
    expect(hasTopPair(snapshot('nocard'))).toBe(true);
    expect(hasTopPair(snapshot('none'))).toBe(false);
    expect(hasTopPair(snapshot('disk'))).toBe(false);
    expect(hasTopPair(snapshot('off'))).toBe(false);
    const codingOnly = { pairs: { ...NO_PAIRS, lists: [{ ...listOf(snapshot('card32'), 'general'), top: null }, listOf(snapshot('card32'), 'coding')] } };
    expect(hasTopPair(codingOnly)).toBe(true);
  });
});

describe('the button at the foot of the step', () => {
  const list = listOf(snapshot('card32'), 'general');

  it('is "Set up and start" beside "Choose manually", and off while the build cannot set a pair up by itself', () => {
    expect(primaryOf({ chosen: chosenPair(list, null), canSetUp: false })).toEqual({ action: 'set_up', disabled: true, reason: 'unavailable', alternative: true });
  });

  it('is on when the shell can set a pair up and the pair is one it can', () => {
    expect(primaryOf({ chosen: chosenPair(list, null), canSetUp: true })).toEqual({ action: 'set_up', disabled: false, reason: null, alternative: true });
    expect(primaryOf({ chosen: pairOf(list, 'gpt-oss-20b'), canSetUp: true }).disabled).toBe(false);
  });

  it('stays off for a pair the one button cannot set up, whatever the build', () => {
    const manual = { ...pairOf(list, 'gpt-oss-20b'), setup: { kind: 'manual', because: 'needs_prepared_model' } } as const;
    // and says why: a pair set up by hand, or one whose place this build cannot tell, is never a button that is off with no reason
    expect(primaryOf({ chosen: manual, canSetUp: true })).toEqual({ action: 'set_up', disabled: true, reason: 'by_hand', alternative: true });
    const unplaced = { ...pairOf(list, 'gpt-oss-20b'), placement: null };
    expect(primaryOf({ chosen: unplaced, canSetUp: true })).toEqual({ action: 'set_up', disabled: true, reason: 'place_unknown', alternative: true });
    const unreadable = { ...pairOf(list, 'gpt-oss-20b'), setup: { kind: 'unknown' } } as const;
    expect(primaryOf({ chosen: unreadable, canSetUp: true }).reason).toBe('by_hand');
  });

  it('is "Choose manually" alone when nothing fits', () => {
    for (const name of ['none', 'disk', 'off'] as const) {
      const empty = listOf(snapshot(name), 'general');
      expect(primaryOf({ chosen: chosenPair(empty, null), canSetUp: true }), name).toEqual({ action: 'choose_manually', disabled: false, reason: null, alternative: false });
      expect(primaryOf({ chosen: chosenPair(empty, null), canSetUp: false }), name).toMatchObject({ action: 'choose_manually', disabled: false });
    }
  });

  it('asks the shell for exactly what the card shows', () => {
    expect(requestOf(pairOf(list, 'gpt-oss-20b'))).toEqual({ id: 'gpt-oss-20b', context: 32768, placement: 'card' });
    const experts = listOf(snapshot('card8'), 'general').top;
    expect(experts && requestOf(experts)).toEqual({ id: 'qwen3-30b-a3b-instruct-2507', context: 32768, placement: 'experts_in_memory' });
    const manual = listOf(snapshot('strata'), 'general').manual[0];
    expect(manual && requestOf(manual)).toBeNull();
  });
});

describe('the bar of a chosen pair', () => {
  const GB = 1024;

  it('places a model on the card against the card, with the mark at its end', () => {
    const { machine, lists } = fixturePairs('card32');
    const shape = barOf(lists[0]?.alternatives[0]?.placement ?? null, machine);
    // The card's figure counts the picture reader of the pair (857 MiB), as the library's does.
    expect(shape).toEqual({ gpuGb: (19659 + 857) / GB, ramGb: 0, scaleGb: 32607 / GB, markGb: 32607 / GB });
  });

  it('places the experts of the top pair of the demo PC in its 94 GiB beyond the mark of the card', () => {
    const { machine, lists } = fixturePairs('card32');
    expect(barOf(lists[0]?.top?.placement ?? null, machine)).toEqual({ gpuGb: 30570 / GB, ramGb: 50373 / GB, scaleGb: (32607 + 95862) / GB, markGb: 32607 / GB });
  });

  it('places a model on the processor against the system memory', () => {
    const { machine, lists } = fixturePairs('nocard');
    expect(barOf(lists[0]?.top?.placement ?? null, machine)).toEqual({ gpuGb: 0, ramGb: (4711 + 641) / GB, scaleGb: 16, markGb: 16 });
  });

  it('places the experts of a large model in system memory beyond the mark of the card', () => {
    const { machine, lists } = fixturePairs('card8');
    expect(barOf(lists[0]?.top?.placement ?? null, machine)).toEqual({ gpuGb: 6071 / GB, ramGb: 16745 / GB, scaleGb: 8 + 32, markGb: 8 });
  });

  it('draws nothing for a pair that is not judged, and scales to the pair when the machine does not say', () => {
    expect(barOf(null, fixturePairs('card32').machine)).toBeNull();
    expect(barOf({ kind: 'card', context: 8192, lowered_from: null, card_mib: null, ram_mib: null, gpu_layers: null }, null)).toBeNull();
    expect(barOf({ kind: 'card', context: 8192, lowered_from: null, card_mib: 2048, ram_mib: null, gpu_layers: null }, null)).toEqual({ gpuGb: 2, ramGb: 0, scaleGb: 2, markGb: 2 });
    expect(barOf({ kind: 'unknown', context: 8192, lowered_from: null, card_mib: 2048, ram_mib: 2048, gpu_layers: null }, null)).toBeNull();
  });
});

describe('the build of the engine', () => {
  const machine = fixturePairs('card32').machine;
  const top = listOf(snapshot('card32'), 'general').top;

  it('looks the plan up for an engine the product installs by itself on a PC with a card', () => {
    expect(wantsPlan(top, machine)).toBe(true);
  });

  it('does not look it up for an installed engine, a PC without a card, or no pair', () => {
    expect(top && wantsPlan({ ...top, engine_installed: 'b11960' }, machine)).toBe(false);
    expect(wantsPlan(top, fixturePairs('nocard').machine)).toBe(false);
    expect(wantsPlan(null, machine)).toBe(false);
    expect(top && wantsPlan({ ...top, engine_route: { kind: 'adopt' } }, machine)).toBe(false);
  });

  it('cautions only about a build that runs on the processor', () => {
    expect(usesProcessor({ kind: 'cpu', why: 'no_vulkan_library' })).toBe(true);
    expect(usesProcessor({ kind: 'cuda', why: 'nvidia_cuda' })).toBe(false);
    expect(usesProcessor(null)).toBe(false);
  });
});

describe('the groups by engine', () => {
  const general = (): PurposeList => listOf(snapshot('card32'), 'general');
  const first = pairOf(general(), 'qwen3.6-35b-a3b-iq4-xs');
  const second = pairOf(general(), 'mistral-small-3.2-24b');
  const third = pairOf(general(), 'gpt-oss-20b');
  const engine = (backend: string, top: Pair, ...alternatives: Pair[]) => ({
    backend,
    top: { ...top, backend },
    alternatives: alternatives.map((pair) => ({ ...pair, backend })),
  });

  it('has none for a list without them, or with an empty one', () => {
    expect(engineGroupsOf({ ...general(), by_engine: undefined })).toEqual([]);
    expect(engineGroupsOf({ ...general(), by_engine: [] })).toEqual([]);
  });

  it('keeps the order of the library, and leaves out the pairs the list shows already', () => {
    const list = {
      ...general(),
      by_engine: [engine('llama-cpp', first, second), engine('vllm', { ...third, id: 'v-top' }, { ...third, id: 'v-alt' }), engine('strata', { ...third, id: 's-top' })],
    };
    expect(engineGroupsOf(list).map((group) => [group.backend, group.pairs.map((pair) => pair.id)])).toEqual([
      ['vllm', ['v-top', 'v-alt']],
      ['strata', ['s-top']],
    ]);
  });

  it('lists only the model of llama.cpp that the list does not show above, in the groups of the demo PC', () => {
    const groups = engineGroupsOf(listOf(snapshot('strata'), 'general'));
    expect(groups.map((group) => [group.backend, group.pairs.map((pair) => pair.id)])).toEqual([['llama-cpp', ['gpt-oss-120b']]]);
  });

  it('shows an engine whose top is above with only its other pairs', () => {
    const list = { ...general(), by_engine: [engine('llama-cpp', first, { ...second, id: 'own' })] };
    expect(engineGroupsOf(list).map((group) => group.pairs.map((pair) => pair.id))).toEqual([['own']]);
  });

  it('lets a pair of a group be the chosen one, and falls back to the top for an unknown id', () => {
    const list = { ...general(), by_engine: [engine('vllm', { ...third, id: 'v-top' })] };
    expect(chosenPair(list, 'v-top')?.backend).toBe('vllm');
    expect(chosenPair(list, 'nope')?.id).toBe(general().top?.id);
  });
});

describe('the pairs of the engine the person chose (the model step, WIN-174)', () => {
  const general = (): PurposeList => listOf(snapshot('card32'), 'general');
  const third = pairOf(general(), 'gpt-oss-20b');

  it('are its group of the list by engine, then its overall choices, each once', () => {
    const vllm = { ...third, id: 'qwen3-4b-vllm', backend: 'vllm' };
    const list = { ...general(), by_engine: [{ backend: 'vllm', top: vllm, alternatives: [] }] };
    const product = { pairs: { ...fixturePairs('card32'), lists: [list, list] } };
    expect(pairsOfEngine(product, 'vllm').map((pair) => pair.id)).toEqual(['qwen3-4b-vllm']);
    const llama = pairsOfEngine(snapshot('card32'), 'llama-cpp').map((pair) => pair.id);
    expect(llama).toContain('gpt-oss-20b');
    expect(new Set(llama).size).toBe(llama.length);
  });

  it('are none for an engine the library has no pair for on this PC', () => {
    expect(pairsOfEngine(snapshot('card32'), 'ninfer')).toEqual([]);
  });
});

// Found natively (vLLM, 5090): the model step listed "Qwen3 4B (vLLM)" under "Offered for vLLM on this PC"
// and said under it "No tested models are listed for this engine".
describe('the model step says it lists nothing only when it lists nothing', () => {
  it('knows an engine with pairs, one with pairs that fit nowhere, and one without', () => {
    const product = snapshot('rtx4090');
    const engines = ['strata', 'llama-cpp', 'vllm', 'free-token', 'edge0', 'ninfer', 'polystrata', 'basalt'];
    for (const engine of engines) {
      const listed = pairsOfEngine(product, engine).length > 0 || product.pairs.lists.some((list) => (list.too_big ?? []).some((pair) => pair.backend === engine));
      expect(engineOffers(product, engine), engine).toBe(listed);
    }
    expect(engineOffers(product, 'strata')).toBe(true);
    expect(engineOffers(product, null)).toBe(false);
    expect(engineOffers({ pairs: NO_PAIRS }, 'strata')).toBe(false);
  });
});