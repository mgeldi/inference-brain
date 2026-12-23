import { describe, expect, it } from 'vitest';

import { engineTier } from './engineTier';

describe('the engine tiers', () => {
  it('names llama.cpp, Strata, Basalt and Edge0 core and the other four preview, by backend and by family id', () => {
    for (const id of ['llama-cpp', 'llama', 'strata', 'basalt', 'edge0']) expect(engineTier(id), id).toBe('core');
    for (const id of ['vllm', 'freetoken', 'polystrata', 'ninfer']) expect(engineTier(id), id).toBe('preview');
  });
});
