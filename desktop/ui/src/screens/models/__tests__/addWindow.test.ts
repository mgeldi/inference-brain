import { describe, expect, it } from 'vitest';

import type { ProductSnapshot, Route } from '../../../api';
import { loadScenario } from '../../../api/fixtureData';
import { engineAccess, engineOptions } from '../../engines/engineAccess';
import { backendCatalog } from '../../engines/backendCatalog';
import catalogSizes from '../../huggingface/catalogSizes.json';
import { addressOf } from '../add/address';
import { familiesOf, fitOf, listingOf, type Family, type Narrowing } from '../add/families';
import { blockedEngine, orderedHits } from '../add/hits';
import type { RepoHit } from '../../../api/huggingface';

const GIB = 1024 ** 3;
const MEMORY = { card: 24 * GIB, system: 64 * GIB };
const ALL: Narrowing = { query: '', engine: null, fitsOnly: false, engineName: (backend) => backend, locale: 'en' };
const NEEDS_NVIDIA: Route = { kind: 'unavailable', because: 'needs_gpu', vendors: ['nvidia'] };

const { product: READY } = await loadScenario('ready');

type Compatibility = ProductSnapshot['support'][number]['hardware_compatibility'];

function withBasalt(compatibility: Compatibility, route: Route): ProductSnapshot {
  const product = READY;
  return {
    ...product,
    runtimes: product.runtimes.filter((runtime) => runtime.backend !== 'basalt'),
    support: product.support.map((row) => (row.backend === 'basalt' ? { ...row, hardware_compatibility: compatibility } : row)),
    engine_ranking: { ...product.engine_ranking, engines: product.engine_ranking.engines.map((rank) => (rank.backend === 'basalt' ? { ...rank, route } : rank)) },
  };
}

function names(families: readonly Family[]): readonly string[] {
  return families.map((family) => family.name);
}

describe('what an engine is on this PC', () => {
  it('is blocked by an older NVIDIA card although the route says it can be installed', () => {
    expect(engineAccess(withBasalt('incompatible_gpu', { kind: 'automatic' }), 'basalt')).toEqual({ state: 'blocked', reason: 'gpu' });
    expect(engineAccess(withBasalt('driver_too_old', { kind: 'automatic' }), 'basalt')).toEqual({ state: 'blocked', reason: 'driver' });
  });

  it('is blocked without an NVIDIA card although the support row only says unknown', () => {
    expect(engineAccess(withBasalt('unknown', NEEDS_NVIDIA), 'basalt')).toEqual({ state: 'blocked', reason: 'route', route: NEEDS_NVIDIA });
  });

  it('is not blocked by a card nobody could read, nor by a ranking that is not there yet', () => {
    expect(engineAccess(withBasalt('unknown', { kind: 'automatic' }), 'basalt')).toEqual({ state: 'installable' });
    const product = withBasalt('compatible', { kind: 'automatic' });
    expect(engineAccess({ ...product, engine_ranking: { ...product.engine_ranking, engines: [] } }, 'basalt')).toEqual({ state: 'installable' });
  });

  it('stands last in the menus when it cannot run', () => {
    expect(engineOptions(withBasalt('incompatible_gpu', { kind: 'automatic' })).at(-1)?.backend).toBe('basalt');
  });
});

describe('the listed models', () => {
  const usable = withBasalt('compatible', { kind: 'automatic' });
  const older = withBasalt('incompatible_gpu', { kind: 'automatic' });

  it('puts the engines, editions and versions of a model into one family', () => {
    const families = familiesOf(usable, [], MEMORY);
    const qwen = families.filter((family) => family.name.startsWith('Qwen4'));
    expect(names(qwen)).toEqual(['Qwen4-35B-A3B']);
    expect(new Set(qwen[0]?.choices.map((choice) => choice.edition))).toEqual(new Set(['Original', 'Abliterated', 'Uncensored', 'Uncensored Heretic']));
    expect(names(families).filter((name) => name.startsWith('Flint'))).toEqual(['Flint 40B-A2.5B']);
    expect(new Set(names(families)).size).toBe(families.length);
  });

  it('leaves out what only a blocked engine runs, and says how many', () => {
    const shown = listingOf(familiesOf(older, [], MEMORY), older, ALL);
    expect(shown.hidden.length).toBeGreaterThan(0);
    expect(shown.hidden.every((family) => family.choices.every((choice) => choice.backend === 'basalt'))).toBe(true);
    expect(shown.rows.flatMap((row) => row.choices).some((choice) => choice.backend === 'basalt')).toBe(false);
    const all = listingOf(familiesOf(usable, [], MEMORY), usable, ALL);
    expect(all.hidden).toEqual([]);
    expect(all.rows.length).toBe(shown.rows.length + shown.hidden.length);
  });

  it('lists what works now before what needs an update and what needs an engine', () => {
    const states = listingOf(familiesOf(usable, [], MEMORY), usable, ALL).rows.map((row) => ['ready', 'update', 'install'].indexOf(row.shown.state));
    expect(states).toEqual([...states].sort((left, right) => left - right));
    expect(new Set(states).size).toBeGreaterThan(1);
  });

  it('does not depend on the order of the catalog', () => {
    const families = familiesOf(usable, [], MEMORY);
    const order = (list: readonly Family[]): readonly string[] => listingOf(list, usable, ALL).rows.map((row) => row.family.key);
    expect(order([...families].reverse())).toEqual(order(families));
  });

  it('finds words of the name, the edition, the quant and the engine', () => {
    const families = familiesOf(usable, [], MEMORY);
    const found = (query: string): readonly string[] => listingOf(families, usable, { ...ALL, query }).rows.map((row) => row.family.name);
    expect(found('qwen4 heretic')).toEqual(['Qwen4-35B-A3B']);
    expect(found('mistral 5 nano strata')).toHaveLength(1);
    expect(found('flint q4kxl')).toEqual(['Flint 40B-A2.5B']);
    expect(found('no-such-model')).toEqual([]);
  });

  it('keeps only what fits, by the size of the file', () => {
    expect(fitOf(20 * GIB, MEMORY, 'llama-cpp')).toBe('card');
    expect(fitOf(40 * GIB, MEMORY, 'llama-cpp')).toBe('memory');
    expect(fitOf(40 * GIB, MEMORY, 'vllm')).toBe('none');
    expect(fitOf(400 * GIB, MEMORY, 'llama-cpp')).toBe('none');
    expect(fitOf(null, MEMORY, 'llama-cpp')).toBeNull();
    const rows = listingOf(familiesOf(usable, [], MEMORY), usable, { ...ALL, fitsOnly: true }).rows;
    expect(rows.length).toBeGreaterThan(0);
    expect(rows.every((row) => row.shown.fit === 'card' || row.shown.fit === 'memory')).toBe(true);
  });

  it('records a size only for files the catalog lists', () => {
    const listed = new Set(['llama-cpp', 'strata', 'polystrata', 'edge0', 'basalt', 'ninfer', 'vllm', 'freetoken'].flatMap((backend) =>
      ['linux', 'windows'].flatMap((os) => backendCatalog(backend, os).map((entry) => `${entry.target.repo}/${entry.target.file}`))));
    expect(Object.keys(catalogSizes).filter((key) => !listed.has(key))).toEqual([]);
    expect([...listed].filter((key) => !(key in catalogSizes))).toEqual([]);
  });
});

describe('what was typed', () => {
  it('reads links, repositories, paths and words', () => {
    expect(addressOf('https://huggingface.co/acme/Aster-GGUF')).toEqual({ kind: 'repo', repo: 'acme/Aster-GGUF', file: '' });
    expect(addressOf('hf.co/acme/Aster-GGUF/tree/main')).toEqual({ kind: 'repo', repo: 'acme/Aster-GGUF', file: '' });
    expect(addressOf('https://huggingface.co/acme/Aster-GGUF/blob/main/sub/a%20b.gguf?download=true')).toEqual({ kind: 'repo', repo: 'acme/Aster-GGUF', file: 'sub/a b.gguf' });
    expect(addressOf(' acme/Aster-GGUF ')).toEqual({ kind: 'repo', repo: 'acme/Aster-GGUF', file: '' });
    for (const path of ['C:\\models\\a.gguf', '\\\\nas\\models', '/home/me/a.gguf', '~/a.gguf']) expect(addressOf(path)).toEqual({ kind: 'path', path });
    for (const link of ['https://huggingface.co/datasets/acme/x', 'https://example.org/acme/x', 'https://huggingface.co/acme']) expect(addressOf(link)).toEqual({ kind: 'badLink' });
    expect(addressOf('qwen4 35b')).toEqual({ kind: 'words' });
  });
});

describe('the hits of Hugging Face', () => {
  const file = (path: string): RepoHit['files'][number] => ({ path, quant: null, role: 'model', bytes: GIB, sha256: 'a', parts: [] });
  const hit = (repo: string, path: string, task: string | null = null): RepoHit =>
    ({ repo, downloads: 0, likes: 0, gated: false, licence: 'mit', files: [file(path)], fit: null, note: null, task, model_folder: null, architecture: null });
  const older = withBasalt('incompatible_gpu', { kind: 'automatic' });
  const repos = [hit('a/basalt', 'm.basalt'), hit('b/speech', 'm.gguf', 'text-to-speech'), hit('c/chat', 'm.gguf')];
  const filter = { engine: null, fitsOnly: false, gpuGb: 24, ramGb: 64 };

  it('puts what an installed engine reads first and names the engine that keeps a hit from being used', () => {
    expect(orderedHits(repos, older, filter).map((repo) => repo.repo)).toEqual(['c/chat', 'a/basalt', 'b/speech']);
    expect(blockedEngine(hit('a/basalt', 'm.basalt'), older)?.backend).toBe('basalt');
    expect(blockedEngine(hit('c/chat', 'm.gguf'), older)).toBeNull();
  });

  it('keeps only what the chosen engine reads', () => {
    expect(orderedHits(repos, older, { ...filter, engine: 'basalt' }).map((repo) => repo.repo)).toEqual(['a/basalt']);
  });
});
