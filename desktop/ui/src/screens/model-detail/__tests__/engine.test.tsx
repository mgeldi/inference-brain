import { beforeEach, describe, expect, it } from 'vitest';

import type { Dashboard, ProductAction, ProductSnapshot, RuntimeRegistration } from '../../../api';
import { loadScenario, type Scenario } from '../../../api/fixtureData';
import { engineMovedDashboard, setEngineEffect } from '../../../api/fixtureModelDetail';
import { createI18n } from '../../../i18n';
import { engineEligible, engineOptions, modelFormatCode } from '../../../api/engines';

// The engine select of the model page (UI8): which of the registered runtimes the page lists, in
// what state, and what the fixture does with the choice. The filter is the product service's rule
// (`set_engine::row_format` and the support matrix): same kind always, another kind only when it
// declares the file's format; a runtime whose program is gone is listed and disabled. The fixture's
// effect refuses the same cases in the same words, so fixture-green is real-green.

const KEY = 'aster-35b-a3b';
const en = createI18n('en');
const de = createI18n('de');

let ready: Scenario;
let dashboard: Dashboard;
let product: ProductSnapshot;

beforeEach(async () => {
  ready = await loadScenario('ready');
  if (ready.dashboard === null) throw new Error('no dashboard');
  dashboard = ready.dashboard;
  product = ready.product;
});

const ROW = { engine_family: 'llama-cpp', file: 'aster-35b-a3b/aster-35b-a3b.gguf' };

describe('modelFormatCode', () => {
  it('reads the format from the artifact name, the row kind deciding a prepared pack', () => {
    expect(modelFormatCode('a/model.gguf', 'llama-cpp')).toBe('gguf');
    expect(modelFormatCode('a/model.gguf', 'strata')).toBe('gguf_pack');
    expect(modelFormatCode('a/model.gguf', 'polystrata')).toBe('gguf_single');
    expect(modelFormatCode('a/model.gguf', 'vllm')).toBe('gguf');
    expect(modelFormatCode('a/model.gguf'.toUpperCase(), 'llama-cpp')).toBe('gguf');
    expect(modelFormatCode('a/model.ninfer', 'ninfer')).toBe('ninfer_artifact');
    expect(modelFormatCode('a/model.ftw', 'freetoken')).toBe('ftw_directory');
    expect(modelFormatCode('a/model.basalt', 'basalt')).toBe('basalt_pack');
    expect(modelFormatCode('a/folder', 'vllm')).toBe('hf_directory');
    expect(modelFormatCode('a/folder', 'llama-cpp')).toBe('hf_directory');
    expect(modelFormatCode('a/folder', 'freetoken')).toBe('ftw_directory');
  });
});

describe('engineEligible', () => {
  it('keeps the row kind and admits a kind that declares the file format', () => {
    expect(engineEligible(ROW, { backend: 'llama-cpp' }, product.support)).toBe(true);
    expect(engineEligible(ROW, { backend: 'vllm' }, product.support)).toBe(false);
    expect(engineEligible(ROW, { backend: 'strata' }, product.support)).toBe(false);
    // A GGUF file names gguf, and only llama.cpp declares gguf.
    const folder = { engine_family: 'llama-cpp', file: 'a/folder' };
    expect(engineEligible(folder, { backend: 'vllm' }, product.support)).toBe(true);
    expect(engineEligible(folder, { backend: 'ninfer' }, product.support)).toBe(false);
    // A prepared Strata pack belongs to Strata's kind alone.
    const pack = { engine_family: 'strata', file: 'a/pack.gguf' };
    expect(engineEligible(pack, { backend: 'llama-cpp' }, product.support)).toBe(false);
    expect(engineEligible(pack, { backend: 'polystrata' }, product.support)).toBe(false);
    expect(engineEligible(pack, { backend: 'strata' }, product.support)).toBe(true);
    // A kind the support matrix does not name reads nothing.
    expect(engineEligible(ROW, { backend: 'nope' }, product.support)).toBe(false);
  });
});

describe('engineOptions', () => {
  it('lists every llama.cpp build for a GGUF row and none of the other kinds', () => {
    const options = engineOptions(ROW, 'llama-cpp-b12359', product.runtimes, product.support, new Map());
    const ids = options.map((option) => option.id);
    expect(ids).toContain('llama-cpp-b12359');
    expect(ids).toContain('llama-cpp-turboquant');
    expect(ids).toContain('llama-cpp-b11574');
    expect(ids).toContain('llama-cpp-tq-0.3.1');
    expect(ids).toContain('llama-cpp-mtp-fix');
    expect(ids).not.toContain('strata-0.9.2');
    expect(ids).not.toContain('ninfer-0.7.0');
    expect(ids).not.toContain('freetoken-0.4.1');
  });

  it('names each option with its label and version, marks the current one, and disables the missing program', () => {
    const missing = new Map<string, boolean>([['llama-cpp-b11574', true]]);
    const options = engineOptions(ROW, 'llama-cpp-b12359', product.runtimes, product.support, missing);
    const current = options.find((option) => option.current);
    expect(current?.id).toBe('llama-cpp-b12359');
    expect(current?.version).toBe('b12359');
    expect(current?.programMissing).toBe(false);
    const fork = options.find((option) => option.id === 'llama-cpp-turboquant');
    expect(fork?.label).toContain('turboquant');
    expect(fork?.programMissing).toBe(false);
    const gone = options.find((option) => option.id === 'llama-cpp-b11574');
    expect(gone?.programMissing).toBe(true);
  });

  it('keeps the runtime the row runs on even when its program is gone', () => {
    const missing = new Map<string, boolean>([['llama-cpp-b12359', true]]);
    const options = engineOptions(ROW, 'llama-cpp-b12359', product.runtimes, product.support, missing);
    expect(options.find((option) => option.current)?.programMissing).toBe(true);
  });

  it('lists the adopted builds of the row kind beside managed and configured ones', () => {
    const ids = engineOptions(ROW, 'llama-cpp-b12359', product.runtimes, product.support, new Map())
      .map((option) => `${option.id}:${option.backend}`);
    expect(ids).toContain('llama-cpp-turboquant:llama-cpp');
    expect(ids).toContain('llama-cpp-mtp-fix:llama-cpp');
  });
});

function setEngine(runtime: string, key = KEY): Extract<ProductAction, { action: 'set_model_engine' }> {
  return { action: 'set_model_engine', key, runtime };
}

describe('the fixture effect refuses what the service refuses, in the service words', () => {
  it('refuses an unknown runtime', () => {
    const effect = setEngineEffect(product, setEngine('nope'));
    expect(effect.error).toBe('runtime `nope` is not registered');
    expect(effect.product).toBe(product);
  });

  it('refuses a runtime whose program is gone, naming the program', () => {
    const effect = setEngineEffect(product, setEngine('llama-cpp-b11574'));
    const runtime = product.runtimes.find((candidate) => candidate.id === 'llama-cpp-b11574');
    if (runtime === undefined) throw new Error('the fixture lists the build');
    expect(effect.error).toBe(`runtime executable ${runtime.program} does not exist`);
  });

  it('refuses an unknown row', () => {
    const effect = setEngineEffect(product, setEngine('llama-cpp-b12359', 'ghost'));
    expect(effect.error).toBe('model `ghost` is not registered');
  });

  it('refuses a kind that cannot read the file', () => {
    const vllm: RuntimeRegistration = {
      id: 'vllm-0.29.0',
      backend: 'vllm',
      label: 'vLLM',
      version: '0.29.0',
      program: '/opt/vllm/bin/vllm',
      runtime_dir: null,
      ownership: 'managed',
      source: null,
      integrity: null,
      previous: [],
    };
    const snapshot: ProductSnapshot = { ...product, runtimes: [...product.runtimes, vllm] };
    const effect = setEngineEffect(snapshot, setEngine('vllm-0.29.0'));
    expect(effect.error).toBe("runtime `vllm-0.29.0` runs vllm, which cannot read this model's gguf file");
    expect(effect.product).toBe(snapshot);
  });

  it('writes the row of an accepted switch: its engine moves, nothing else does', () => {
    const effect = setEngineEffect(product, setEngine('llama-cpp-turboquant'));
    expect(effect.error).toBeNull();
    expect(effect.backend).toBe('llama-cpp');
    const row = effect.product.catalog.models.find((candidate) => candidate.key === KEY);
    expect(row?.runtime_id).toBe('llama-cpp-turboquant');
    expect(row?.backend).toBe('llama-cpp');
    expect(row?.fields.backend_runtime).toBe('llama-cpp-turboquant');
    expect(row?.fields.backend_kind).toBe('llama-cpp');
    const other = effect.product.catalog.models.find((candidate) => candidate.key === 'dune-scout-17b');
    expect(other?.runtime_id).toBe('llama-cpp-b12359');
  });

  it('moves the model list row so the page shows the new engine', () => {
    const effect = setEngineEffect(product, setEngine('llama-cpp-turboquant'));
    const runtime = effect.product.runtimes.find((candidate) => candidate.id === 'llama-cpp-turboquant');
    if (runtime === undefined) throw new Error('the runtime is listed');
    const moved = engineMovedDashboard(dashboard, KEY, runtime);
    const row = moved.models.models.find((candidate) => candidate.key === KEY);
    expect(row?.backend_runtime).toBe('llama-cpp-turboquant');
    expect(row?.engine_family).toBe('llama-cpp');
    expect(row?.backend_program).toBe(runtime.program);
    const untouched = moved.models.models.find((candidate) => candidate.key === 'dune-scout-17b');
    expect(untouched?.backend_runtime).toBe('llama-cpp');
  });
});

describe('the engine card', () => {
  it('says in both languages that the speed history starts fresh on the new engine', () => {
    const words = (i18n: typeof en): string =>
      i18n.t('modelDetail.engine.confirmBody', { engine: 'llama.cpp turboquant fork' });
    expect(words(en)).toBe('Run this model on llama.cpp turboquant fork? Its speed history starts fresh on the new engine.');
    expect(words(de)).toBe('Dieses Modell mit llama.cpp turboquant fork ausführen? Die Tempo-Historie beginnt mit der neuen Engine von vorn.');
  });

  it('words a missing program in both languages', () => {
    expect(en.t('modelDetail.engine.missing')).toBe('Program missing');
    expect(de.t('modelDetail.engine.missing')).toBe('Programm fehlt');
  });
});
