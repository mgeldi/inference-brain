import { describe, expect, it } from 'vitest';

import type { ProductSnapshot } from '../../../api';
import { loadScenario } from '../../../api/fixtureData';
import { GGUF, needsPack, pairKeys, pickFor, unreadingEngine } from '../readers';

// R2-1 (F-b, the small part): a file the wizard adds goes to the engine that is set up. When that
// engine cannot start it as it is, the step says so before Loading does. A model that is already a row
// of the catalog is not judged here: it was configured for its engine, with what that engine needs.

const STRATA_ROW = 'gguf_pack';

async function product(registered: readonly string[]): Promise<ProductSnapshot> {
  const { product: base } = await loadScenario('ready');
  return {
    ...base,
    runtimes: base.runtimes.filter((runtime) => registered.includes(runtime.backend)),
    support: base.support.map((entry) => ({ ...entry, model_formats: [entry.backend === 'strata' ? STRATA_ROW : entry.backend === 'llama-cpp' ? 'gguf' : entry.model_formats[0] ?? ''] })),
  };
}

describe('the engine a file that the wizard adds would be handed to, when it cannot read it as it is', () => {
  it('is named when only an engine that needs more than the file is set up (Strata adopted, nothing else)', async () => {
    expect(unreadingEngine(await product(['strata']))).toBe('strata');
    expect(unreadingEngine(await product(['strata']), 'GGUF')).toBe('strata');
    expect(GGUF).toBe('gguf');
  });

  it('is the first engine that is set up, the one `runtimeFor` falls back to', async () => {
    const base = await product(['strata', 'polystrata']);
    expect(base.runtimes[0]?.backend).toBe('strata');
    expect(unreadingEngine(base)).toBe('strata');
  });

  it('is none when an engine that reads the format is set up, whichever comes first', async () => {
    expect(unreadingEngine(await product(['llama-cpp']))).toBeNull();
    expect(unreadingEngine(await product(['strata', 'llama-cpp']))).toBeNull();
  });

  it('is none while no engine is set up, and for a format an engine that is set up reads as it is', async () => {
    expect(unreadingEngine(await product([]))).toBeNull();
    const base = await product(['strata']);
    expect(unreadingEngine(base, 'safetensors')).toBe('strata');
    const reading = { ...base, support: base.support.map((entry) => (entry.backend === 'strata' ? { ...entry, model_formats: ['safetensors'] } : entry)) };
    expect(unreadingEngine(reading, 'safetensors')).toBeNull();
  });
});

describe('what "Choose" asks for after an engine was chosen', () => {
  const support = [
    { backend: 'llama-cpp', model_formats: ['gguf'] },
    { backend: 'vllm', model_formats: ['hf_directory'] },
    { backend: 'freetoken', model_formats: ['hf_directory', 'ftw_directory'] },
    { backend: 'ninfer', model_formats: ['ninfer_artifact'] },
  ];

  it('is a GGUF file with no engine chosen or for an engine that reads one', () => {
    expect(pickFor({ support }, null)).toBe('gguf');
    expect(pickFor({ support }, 'llama-cpp')).toBe('gguf');
  });

  it('is a .ninfer file for NInfer and a model folder for vLLM and FreeToken', () => {
    expect(pickFor({ support }, 'ninfer')).toBe('ninfer');
    expect(pickFor({ support }, 'vllm')).toBe('folder');
    expect(pickFor({ support }, 'freetoken')).toBe('folder');
  });
});

describe('an engine that runs only prepared models (Strata)', () => {
  it('is told apart from the engines that read a GGUF file as it is', async () => {
    const snapshot = await product(['strata', 'llama-cpp']);
    expect(needsPack(snapshot, 'strata')).toBe(true);
    expect(needsPack(snapshot, 'llama-cpp')).toBe(false);
    expect(needsPack(snapshot, null)).toBe(false);
  });

  it('takes as its models only the rows of the pairs of the library, keyed by the pair', async () => {
    const snapshot = await product(['strata']);
    const keys = pairKeys(snapshot);
    const listed = snapshot.pairs.lists.flatMap((list) => [list.top, ...list.alternatives].filter((pair) => pair !== null).map((pair) => pair.id));
    for (const id of listed) expect(keys.has(id)).toBe(true);
    // A row added by hand (the colleague's `q2-0-2`) is no pair's.
    expect(keys.has('q2-0-2')).toBe(false);
  });
});
