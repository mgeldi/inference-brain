import { describe, expect, it } from 'vitest';

import { engineTier } from './engineTier';

describe('the engine tiers', () => {
  it('names llama.cpp, Strata and Edge0 core and the other five preview, by backend and by family id', () => {
    for (const id of ['llama-cpp', 'llama', 'strata', 'edge0']) expect(engineTier(id), id).toBe('core');
    for (const id of ['vllm', 'freetoken', 'polystrata', 'ninfer', 'basalt']) expect(engineTier(id), id).toBe('preview');
  });
});
