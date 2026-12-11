import { describe, expect, it } from 'vitest';
import { releaseChoices, releaseDefaults } from '../../huggingface/releaseModels';
import { backendCatalog, preferredQuant } from '../backendCatalog';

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

  it('offers the published Inkling packs from both Basalt entry points with pack-specific settings', () => {
    for (const os of ['linux', 'windows']) {
      const list = backendCatalog('basalt', os);
      const choices = releaseChoices(os, 'basalt');
      for (const [repo, filename, version, provenance, kv] of [
        ['jesdga/Inkling-2-Mini-Basalt', 'Inkling-2-Mini-NVFP4-MX8.basalt', '0.5.6', 'upstream-default', 'fp8'],
        ['ykarout/Inkling-2-Mini-Uncensored-Basalt', 'Inkling-2-Mini-Uncensored-NVFP4-MX8-DFlash2.basalt', '0.6.0', 'community', 'int8'],
        ['nathaninline/Inkling-2-Mini-NVFP4-Basalt', 'Inkling-2-Mini-NVFP4.basalt', '0.6.0', 'community', 'fp8'],
      ] as const) {
        const entries = list.filter((entry) => entry.target.repo === repo && entry.target.file === filename);
        expect(entries).toHaveLength(1);
        expect(entries[0]?.provenance).toBe(provenance);
        const choice = choices.find((item) => item.repo === repo && item.file === filename);
        expect(choice?.compatibleSince).toBe(version);
        expect(entries[0]?.target.release).toEqual(choice);
        expect(releaseDefaults('basalt', repo.toLowerCase(), filename)).toMatchObject({
          context: 8192, fields: { kv, args: ['--kv', kv, '--vision', 'dynamic'], capabilities: ['reasoning', 'vision'] },
        });
      }
    }
  });

  it('routes native Qwen4 packs through their complete setup and scopes each published format', () => {
    const choices = (backend: string, os = 'linux') => backendCatalog(backend, os)
      .filter((entry) => entry.label === 'Qwen4-35B-A3B');
    expect(choices('strata').map(({ quant, route, pairId }) => [quant, route, pairId])).toEqual([
      ['Compact', 'pair', 'qwen4-strata-compact'], ['Balanced', 'pair', 'qwen4-strata-balanced'],
      ['Ultra', 'pair', 'qwen4-strata-ultra'],
    ]);
    expect(choices('llama-cpp').map((entry) => entry.quant)).toEqual(['Q4_K_M', 'Q8_0']);
    expect(choices('polystrata').filter((entry) => entry.provenance === 'upstream-default')
      .map((entry) => entry.quant)).toEqual(['UD-Q4_K_XL']);
    const tiers = choices('polystrata');
    expect([16, 20, 24, 32, 64].map((gb) => preferredQuant(tiers, gb * 1e9)?.quant))
      .toEqual(['UD-IQ2_XS', 'UD-Q2_K_XL', 'UD-Q3_K_XL', 'UD-Q4_K_XL', 'UD-Q4_K_XL']);
    expect(choices('ninfer', 'windows')).toHaveLength(0);
    expect(choices('ninfer')[0]?.target.release.defaults?.context).toBe(262144);
    // Basalt's official NVFP4 pack and the community STQ packs use the Hub route with per-pack defaults.
    expect(choices('basalt').map(({ quant, route, pairId }) => [quant, route, pairId])).toEqual([
      ['NVFP4', undefined, undefined],
      ['STQ 3.000bpw-16GB', undefined, undefined],
      ['STQ 2.750bpw-12GB', undefined, undefined],
      ['STQ 2.500bpw-8GB', undefined, undefined],
    ]);
    expect(choices('basalt')[0]?.target.release.compatibleSince).toBe('0.7.1');
    expect(choices('basalt').slice(1).map((entry) => entry.target.release.compatibleSince))
      .toEqual(['0.7.3', '0.7.3', '0.7.3']);
    expect(releaseDefaults('basalt', 'jesdga/qwen4-35b-a3b-basalt', 'Qwen4-35B-A3B-NVFP4.basalt')).toMatchObject({
      context: 8192, fields: { kv: 'int8', args: ['--kv', 'int8', '--vision', 'dynamic'], capabilities: ['reasoning', 'vision'] },
    });
    expect(releaseDefaults('basalt', 'florian862-art/Qwen4-35B-A3B-STQ-Basalt', 'Qwen4-35B-A3B-STQ-2.500bpw-8GB.basalt')).toMatchObject({
      context: 8192, fields: { kv: 'nvfp4', args: ['--kv', 'nvfp4', '--vision', 'dynamic', '--drafter', 'mtp'] },
    });
    for (const backend of ['vllm', 'edge0']) expect(choices(backend)).toHaveLength(0);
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

  it('keeps pre-Qwen4 Strata files available on each previous managed engine', () => {
    for (const [os, previous] of [['linux', '0.1.69'], ['windows', '0.1.70']] as const) {
      const entries = backendCatalog('strata', os);
      expect(entries.find((entry) => entry.quant === 'SQ-20 v2')?.target.release.compatibleSince).toBe(previous);
      expect(entries.find((entry) => entry.label === 'Qwen3.8 Flash-Next Coder')?.target.release.compatibleSince).toBe(previous);
      expect(entries.find((entry) => entry.label === 'Qwen4-35B-A3B')?.target.release.compatibleSince).toBe('0.1.73');
    }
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
