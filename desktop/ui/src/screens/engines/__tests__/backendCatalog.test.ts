import { describe, expect, it } from 'vitest';
import { backendCatalog } from '../backendCatalog';

describe('the model catalog of each installed engine', () => {
  it('keeps the maker’s defaults distinct from alternatives and community packs', () => {
    const list = backendCatalog('basalt', 'linux');
    const flash = list.filter((entry) => entry.label === 'Qwen3.8 Flash-Next');
    expect(flash).toHaveLength(11);
    expect(flash.filter((entry) => entry.provenance === 'upstream-default').map((entry) => entry.quant)).toEqual(['NVFP4-DQ6_K']);
    expect(list.find((entry) => entry.label.startsWith('ERNIE'))?.provenance).toBe('community');
    expect(list.some((entry) => entry.label === 'Hy4-Flash' && entry.quant === 'NVFP4')).toBe(true);
    expect(list.every((entry) => entry.target.file.endsWith('.basalt'))).toBe(true);
  });

  it('uses the same artifact with the engine chosen by the user', () => {
    const path = 'Inkling-2-Mini-UD-Q4_K_XL.gguf';
    for (const backend of ['llama-cpp', 'strata', 'polystrata']) {
      const item = backendCatalog(backend, 'linux').find((entry) => entry.target.file === path);
      expect(item?.target.repo).toBe('unsloth/Inkling-2-Mini-GGUF');
      expect(item?.target.release.backend).toBe(backend);
    }
    const strata = backendCatalog('strata', 'linux');
    expect(strata.find((entry) => entry.quant === 'SQ-20 v2')?.provenance).toBe('upstream-default');
    expect(strata.some((entry) => entry.label === 'Qwen3.8 Flash-Next' && entry.quant === 'UD-IQ1_S')).toBe(false);
  });

  it('offers only working setup routes on the selected platform', () => {
    expect(backendCatalog('ninfer', 'windows').every((entry) => entry.target.release.version === '0.9.1')).toBe(true);
    expect(backendCatalog('ninfer', 'windows').some((entry) => entry.label === 'Inkling 2 Mini')).toBe(false);
    expect(backendCatalog('ninfer', 'linux').some((entry) => entry.label === 'Inkling 2 Mini')).toBe(true);
    expect(backendCatalog('polystrata', 'windows').some((entry) => entry.label === 'GLM 5.3 Flash')).toBe(false);
    expect(backendCatalog('polystrata', 'linux').some((entry) => entry.label === 'GLM 5.3 Flash')).toBe(true);
    for (const entry of backendCatalog('edge0', 'linux')) expect(entry.route).toBe('folder');
    for (const entry of backendCatalog('vllm', 'linux')) expect(entry.route).toBe('vllm');
    expect(backendCatalog('freetoken', 'linux').find((entry) => entry.route === 'pair')?.pairId).toBe('qwen3-4b-freetoken');
  });
});
