import { describe, expect, it } from 'vitest';

import { BUILD_KINDS, BUILD_WHYS, InstallPlanSchema } from '../../../api/engines';
import { installPlan } from '../../../api/fixtureEngines';
import type { BuildChoice } from '../../../api';
import { createI18n } from '../../../i18n';
import { planBuildName, planBuildWords } from '../words';

// S-08: the plan says which build it installs and why. Every code the library writes has words in
// both languages, and the words leave no placeholder open.

describe('the build a plan installs', () => {
  it('has a name and a sentence in English and German for every kind and every reason the library writes', () => {
    const english = createI18n('en');
    const german = createI18n('de');
    for (const kind of BUILD_KINDS) {
      const build: BuildChoice = { kind, why: 'requested' };
      expect(planBuildName(english, build), kind).not.toMatch(/^engines\./);
      expect(planBuildName(german, build), kind).not.toMatch(/^engines\./);
      expect(planBuildName(german, build), kind).toContain('Variante');
    }
    for (const why of BUILD_WHYS) {
      const build: BuildChoice = { kind: 'cpu', why };
      for (const i18n of [english, german]) {
        const words = planBuildWords(i18n, build);
        expect(words, `${i18n.language} ${why}`).not.toMatch(/^engines\./);
        expect(words, `${i18n.language} ${why}`).not.toMatch(/\{\w+\}/);
        expect(words.length, why).toBeGreaterThan(10);
      }
      expect(planBuildWords(german, build), why).not.toBe(planBuildWords(english, build));
    }
  });

  it('names the build and what to do when the card cannot be used', () => {
    const english = createI18n('en');
    expect(planBuildName(english, { kind: 'cuda', why: 'nvidia_cuda' })).toBe('CUDA build');
    expect(planBuildName(english, { kind: 'vulkan', why: 'card_vulkan' })).toBe('Vulkan build');
    expect(planBuildWords(english, { kind: 'vulkan', why: 'amd_vulkan' })).toContain('Offered, untested (no AMD hardware)');
    expect(planBuildWords(createI18n('de'), { kind: 'vulkan', why: 'amd_vulkan' })).toContain('Angeboten, ungetestet (keine AMD-Hardware)');
    expect(planBuildWords(english, { kind: 'cpu', why: 'no_vulkan_library' })).toContain('libvulkan1');
    expect(planBuildWords(english, { kind: 'cpu', why: 'no_vulkan_library' })).toContain('set up again');
    expect(planBuildWords(english, { kind: 'vulkan', why: 'nvidia_no_cuda' })).toContain('CUDA libraries');
    expect(planBuildWords(createI18n('de'), { kind: 'cpu', why: 'no_card' })).toBe('CPU, weil keine Grafikkarte gefunden wurde.');
  });

  it('reads the build of a plan, and a plan without one, and a word it does not know as unknown', () => {
    const plan = installPlan('a', 'llama-cpp', 'llama.cpp', 'b1', 'linux');
    expect(InstallPlanSchema.parse({ ...plan, build: { kind: 'cuda', why: 'nvidia_cuda' } }).build).toEqual({ kind: 'cuda', why: 'nvidia_cuda' });
    expect(InstallPlanSchema.parse({ ...plan, build: undefined }).build).toBeNull();
    expect(InstallPlanSchema.parse({ ...plan, build: { kind: 'tpu', why: 'future' } }).build).toEqual({ kind: 'unknown', why: 'unknown' });
  });
});
