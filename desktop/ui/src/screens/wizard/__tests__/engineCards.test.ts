import { describe, expect, it } from 'vitest';

import type { ProductSnapshot } from '../../../api';
import { loadScenario } from '../../../api/fixtureData';
import type { ScenarioName } from '../../../api/fixtureOptions';
import { withPlatform } from '../../../api/fixtureEngines';
import { EngineRankingSchema } from '../../../api/ranking';
import rankingWire from '../../../api/wire/ranking.json';
import { actionOf, engineCards, firstChoice, installable, installInstead, type EngineCard } from '../engines';
import { adoptablePrograms } from '../found';
import { FoundInstallSchema } from '../../../api/setup';

// R2-1: the cards of the engine step are the library's ranking, all of them, and the primary button
// follows the route of the chosen card. Nothing here ranks.

async function scene(name: ScenarioName, platform: 'linux' | 'windows' = 'linux') {
  const scenario = await loadScenario(name);
  return withPlatform(scenario.product, platform);
}

/** The scenario's machine with the ranking the Rust types wrote for `name`. */
function ranked(product: ProductSnapshot, name: keyof typeof rankingWire): ProductSnapshot {
  return { ...product, engine_ranking: EngineRankingSchema.parse(rankingWire[name]) };
}

function card(cards: readonly EngineCard[], backend: string): EngineCard {
  const found = cards.find((candidate) => candidate.backend === backend);
  if (found === undefined) throw new Error(`no card ${backend}`);
  return found;
}

describe('every engine the product has an adapter for is a card', () => {
  it('lists all eight, in the library order, on either system', async () => {
    for (const platform of ['linux', 'windows'] as const) {
      const cards = engineCards(await scene('empty', platform));
      expect(cards.map((entry) => entry.backend).sort()).toEqual(['basalt', 'edge0', 'freetoken', 'llama-cpp', 'ninfer', 'polystrata', 'strata', 'vllm']);
      expect(cards.map((entry) => entry.place)).toEqual([1, 2, 3, 4, 5, 6, 7, 8]);
      expect(cards.filter((entry) => entry.recommended)).toHaveLength(1);
    }
  });

  it('recommends Strata on the fixture machine, and gives every card its family', async () => {
    const cards = engineCards(await scene('empty'));
    expect(cards[0]).toMatchObject({ backend: 'strata', family: 'strata', recommended: true });
    expect(card(cards, 'polystrata').family).toBe('polystrata');
    expect(card(cards, 'llama-cpp').family).toBe('llama');
    expect(firstChoice(cards)).toBe('strata');
  });

  it('leaves an engine this build has no name for out of the list', async () => {
    const product = await scene('empty');
    const engines = [...product.engine_ranking.engines, { backend: 'future-engine', place: 8, recommended: false, route: { kind: 'adopt' as const }, reasons: [], cautions: [] }];
    const cards = engineCards({ ...product, engine_ranking: { ...product.engine_ranking, engines } });
    expect(cards).toHaveLength(8);
  });

  it('has no cards for a producer that does not say', async () => {
    const product = await scene('empty');
    const cards = engineCards({ ...product, engine_ranking: { basis: 'declared', engines: [], skipped: [] } });
    expect(cards).toEqual([]);
    expect(firstChoice(cards)).toBeNull();
  });
});

describe('the primary button follows the route of the chosen card', () => {
  it('installs what the product installs and adopts what only exists', async () => {
    const cards = engineCards(await scene('empty'));
    expect(actionOf(card(cards, 'llama-cpp'))).toBe('install');
    expect(actionOf(card(cards, 'strata'))).toBe('install');
    // Linux builds PolyStrata, Edge0 and NInfer from pinned source: the three install too, as does Basalt from its archive (an RTX 5090 is the fixture's card).
    for (const backend of ['polystrata', 'edge0', 'ninfer', 'basalt']) expect(actionOf(card(cards, backend)), backend).toBe('install');
    // What the product has no recipe for on a system is adopted.
    expect(actionOf({ ...card(cards, 'polystrata'), route: { kind: 'adopt' } })).toBe('adopt');
    const windows = engineCards(await scene('empty', 'windows'));
    expect(actionOf(card(windows, 'strata'))).toBe('install');
    expect(actionOf(card(windows, 'vllm'))).toBe('install');
    expect(actionOf(card(windows, 'freetoken'))).toBe('install');
    // Basalt installs from its archive on Windows too, with the CUDA 13 runtime DLLs beside it.
    expect(actionOf(card(windows, 'basalt'))).toBe('install');
  });

  it('offers PolyStrata and the RTX 5090 build of NInfer on the Windows fixture', async () => {
    const windows = engineCards(await scene('empty', 'windows'));
    expect(actionOf(card(windows, 'ninfer'))).toBe('install');
    expect(actionOf(card(windows, 'polystrata'))).toBe('install');
  });

  it('continues with an engine that is registered already', async () => {
    const product = await scene('ready');
    const cards = engineCards(product);
    expect(card(cards, 'llama-cpp').installed?.backend).toBe('llama-cpp');
    expect(actionOf(card(cards, 'llama-cpp'))).toBe('continue');
    // Only Edge0, Basalt and vLLM have no build in the scenario: the others are there, so no plan is looked up for them.
    expect(installable(cards)).toEqual(['edge0', 'basalt', 'vllm']);
  });

  it('starts on an engine that is there already, so that the step is done and the button goes on', async () => {
    const cards = engineCards(await scene('ready'));
    expect(cards[0]?.backend).toBe('strata');
    expect(firstChoice(cards)).toBe('strata');
    const product = await scene('empty');
    const runtime = (await scene('ready')).runtimes.find((candidate) => candidate.backend === 'llama-cpp');
    if (runtime === undefined) throw new Error('the ready scenario has llama.cpp');
    const withLlama = engineCards({ ...product, runtimes: [runtime] });
    expect(card(withLlama, 'strata').recommended).toBe(true);
    expect(firstChoice(withLlama)).toBe('llama-cpp');
    expect(actionOf(card(withLlama, 'llama-cpp'))).toBe('continue');
  });

  it('starts on the engine of the pair the person left, when it can be chosen, and on the first of the ranking without one', async () => {
    const cards = engineCards(await scene('empty'));
    expect(firstChoice(cards, null)).toBe('strata');
    expect(firstChoice(cards, 'llama-cpp')).toBe('llama-cpp');
    expect(firstChoice(cards, 'no-such-engine')).toBe('strata');
    const amd = engineCards(ranked(await scene('empty'), 'amd_linux'));
    expect(card(amd, 'vllm').selectable).toBe(false);
    expect(firstChoice(amd, 'vllm')).toBe('llama-cpp');
  });

  it('still starts on an engine that is there already, whatever the hint says', async () => {
    const product = await scene('empty');
    const runtime = (await scene('ready')).runtimes.find((candidate) => candidate.backend === 'llama-cpp');
    if (runtime === undefined) throw new Error('the ready scenario has llama.cpp');
    expect(firstChoice(engineCards({ ...product, runtimes: [runtime] }), 'vllm')).toBe('llama-cpp');
  });

  it('looks up the tested version of the engines that install by themselves, and of no other', async () => {
    // Linux too: Edge0, PolyStrata and NInfer are built there from pinned source, so all eight have a tested version to look up.
    expect([...installable(engineCards(await scene('empty')))].sort()).toEqual(['basalt', 'edge0', 'freetoken', 'llama-cpp', 'ninfer', 'polystrata', 'strata', 'vllm']);
    expect([...installable(engineCards(await scene('empty', 'windows')))].sort()).toEqual(['basalt', 'edge0', 'freetoken', 'llama-cpp', 'ninfer', 'polystrata', 'strata', 'vllm']);
  });
});

describe('the recommendation changes with the machine and with the measurements', () => {
  it('recommends llama.cpp when a newer build of it measured faster', async () => {
    const cards = engineCards(ranked(await scene('empty'), 'nvidia_linux_llama_newer_build_faster'));
    expect(firstChoice(cards)).toBe('llama-cpp');
    expect(card(cards, 'llama-cpp').recommended).toBe(true);
    expect(card(cards, 'strata').recommended).toBe(false);
  });

  it('recommends llama.cpp on an AMD card and shows the NVIDIA engines as not available', async () => {
    const cards = engineCards(ranked(await scene('empty'), 'amd_linux'));
    expect(firstChoice(cards)).toBe('llama-cpp');
    for (const backend of ['vllm', 'ninfer', 'strata', 'polystrata', 'basalt']) {
      expect(card(cards, backend).selectable, backend).toBe(false);
    }
  });

  it('recommends llama.cpp on a PC without a card', async () => {
    const cards = engineCards(ranked(await scene('empty'), 'cpu_only_linux'));
    expect(firstChoice(cards)).toBe('llama-cpp');
    expect(card(cards, 'llama-cpp').cautions.map((reason) => reason.code)).toEqual(['no_gpu_found']);
  });

  it('offers nothing to choose on a system the product does not run on', async () => {
    const cards = engineCards(ranked(await scene('empty'), 'mac'));
    expect(cards).toHaveLength(8);
    expect(firstChoice(cards)).toBeNull();
    expect(cards.every((entry) => actionOf(entry) === 'blocked')).toBe(true);
  });
});

describe('the way to an engine the product installs, when the chosen one is the person\'s own', () => {
  it('offers the first engine that installs by itself when the chosen card is adopted or guided', async () => {
    const cards = engineCards(await scene('empty'));
    // Strata installs by itself on Linux with an NVIDIA card and is the first of the ranking.
    const adopted = (backend: string): EngineCard => ({ ...card(cards, backend), route: { kind: 'adopt' } });
    expect(installInstead(cards, adopted('polystrata'))?.backend).toBe('strata');
    expect(installInstead(cards, adopted('ninfer'))?.backend).toBe('strata');
    // The two Linux builds from source are installed by themselves: there is nothing to put in their place.
    expect(installInstead(cards, card(cards, 'polystrata'))).toBeNull();
    expect(installInstead(cards, card(cards, 'ninfer'))).toBeNull();
    const windows = engineCards(await scene('empty', 'windows'));
    expect(installInstead(windows, { ...card(windows, 'vllm'), route: { kind: 'guided', layer: 'WSL2' } })?.backend).toBe('strata');
    expect(installInstead(windows, card(windows, 'strata'))).toBeNull();
  });

  it('offers nothing when the chosen engine installs itself, is there, or cannot be chosen, and nothing when no engine installs itself', async () => {
    const cards = engineCards(await scene('empty'));
    expect(installInstead(cards, card(cards, 'llama-cpp'))).toBeNull();
    expect(installInstead(cards, card(cards, 'strata'))).toBeNull();
    expect(installInstead(cards, null)).toBeNull();
    const mac = engineCards(ranked(await scene('empty'), 'mac'));
    expect(installInstead(mac, card(mac, 'strata'))).toBeNull();
    const installed = engineCards(await scene('ready'));
    expect(installInstead(installed, card(installed, 'strata'))).toBeNull();
  });
});

describe('the programs the scan found, by the engine they belong to', () => {
  const llama = FoundInstallSchema.parse({ kind: 'llama-server-path', path: '/usr/bin/llama-server', engine_hint: 'llama-cpp', model_count: 0, bytes: 0 });
  const strata = FoundInstallSchema.parse({ kind: 'llama-server-path', path: '/opt/strata/bin/strata-server', engine_hint: 'strata', model_count: 0, bytes: 0 });
  const models = FoundInstallSchema.parse({ kind: 'lm-studio-models', path: '~/.lmstudio/models', engine_hint: 'llama-cpp', model_count: 4, bytes: 9 });

  it('names the engine of each program, llama.cpp when the scan says none, and leaves models and runtime folders out', () => {
    expect(adoptablePrograms([models, llama, strata])).toEqual([
      { path: '/usr/bin/llama-server', backend: 'llama-cpp' },
      { path: '/opt/strata/bin/strata-server', backend: 'strata' },
    ]);
    const unhinted = FoundInstallSchema.parse({ kind: 'llama-server-path', path: '/x/llama-server', model_count: 0, bytes: 0 });
    expect(adoptablePrograms([unhinted])).toEqual([{ path: '/x/llama-server', backend: 'llama-cpp' }]);
    expect(adoptablePrograms([models])).toEqual([]);
  });
});
