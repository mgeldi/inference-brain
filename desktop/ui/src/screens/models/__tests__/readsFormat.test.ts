import { describe, expect, it } from 'vitest';

import type { ProductSnapshot } from '../../../api';
import { readsFormat, runtimeFor } from '../addModel';

// R2-1 (F-b, the small part): the support rows carry codes (`gguf`) and the file says `gguf` or `GGUF`. The
// codes of the real support matrix (src/product/recipes.rs `formats()`, `ModelFormat`): only llama.cpp reads
// a GGUF file as it is; Strata needs a pack and more, so its code (`gguf_pack`) is another.

const support = [
  { backend: 'llama-cpp', model_formats: ['gguf'] },
  { backend: 'strata', model_formats: ['gguf_pack'] },
  { backend: 'vllm', model_formats: ['hf_directory'] },
];
const runtimes = [
  { id: 'strata-0.9.2', backend: 'strata' },
  { id: 'llama-cpp-b1', backend: 'llama-cpp' },
] as unknown as ProductSnapshot['runtimes'];

describe('which engine reads a file as it is', () => {
  it('matches the format code whatever the case of the extension', () => {
    expect(readsFormat(support, 'llama-cpp', 'gguf')).toBe(true);
    expect(readsFormat(support, 'llama-cpp', 'GGUF')).toBe(true);
  });

  it('does not take a row that says more than the word for an engine that reads the file alone', () => {
    expect(readsFormat(support, 'strata', 'gguf')).toBe(false);
    expect(readsFormat(support, 'vllm', 'gguf')).toBe(false);
    expect(readsFormat(support, 'unknown-engine', 'gguf')).toBe(false);
  });

  it('preselects the engine that reads the file, not the first that is registered', () => {
    expect(runtimeFor('~/m/y.gguf', runtimes, support)).toBe('llama-cpp-b1');
    expect(runtimeFor('~/m/y.GGUF', runtimes, support)).toBe('llama-cpp-b1');
  });

  it('falls back to the first registered engine when none reads it, and to nothing when none is registered', () => {
    expect(runtimeFor('~/m/y.safetensors', runtimes, support)).toBe('strata-0.9.2');
    expect(runtimeFor('~/m/y.gguf', [], support)).toBeNull();
  });
});

describe('a file added from disk', () => {
  it('preselects NInfer for a .ninfer artifact, by the support matrix the daemon serves', async () => {
    const { loadScenario } = await import('../../../api/fixtureData');
    const loaded = await loadScenario('windows');
    const served = loaded.product.support;
    const installed = [
      { id: 'llama-cpp-b11960', backend: 'llama-cpp' },
      { id: 'ninfer-0.9.1', backend: 'ninfer' },
    ] as unknown as ProductSnapshot['runtimes'];
    expect(runtimeFor('C:/models/qwen3_8_27b.ninfer', installed, served)).toBe('ninfer-0.9.1');
    expect(runtimeFor('C:/models/Qwen3.5-2B-Q4_K_M.gguf', installed, served)).toBe('llama-cpp-b11960');
  });

  it('preselects Basalt for a .basalt file, by the support matrix the daemon serves', async () => {
    const { loadScenario } = await import('../../../api/fixtureData');
    const loaded = await loadScenario('windows');
    const served = loaded.product.support;
    const installed = [
      { id: 'llama-cpp-b11960', backend: 'llama-cpp' },
      { id: 'basalt-0.4.1', backend: 'basalt' },
    ] as unknown as ProductSnapshot['runtimes'];
    expect(runtimeFor('C:/models/Qwen3.8-27B.basalt', installed, served)).toBe('basalt-0.4.1');
    expect(runtimeFor('C:/models/Qwen3.8-27B.BASALT', installed, served)).toBe('basalt-0.4.1');
  });

  it('keeps a dot before a digit in the name of a folder', async () => {
    const { nameFrom } = await import('../addModel');
    expect(nameFrom('C:/models/qwen3-0.6b')).toBe('qwen3-0.6b');
    expect(nameFrom(String.raw`C:\models\qwen3-0.6b`)).toBe('qwen3-0.6b');
    expect(nameFrom('C:/models/qwen3-0.6b/')).toBe('qwen3-0.6b');
    expect(nameFrom('C:/models/qwen3_8_27b.ninfer')).toBe('qwen3_8_27b');
    expect(nameFrom('/m/Qwen3.5-2B-Q4_K_M.gguf')).toBe('Qwen3.5-2B-Q4_K_M');
  });
});
