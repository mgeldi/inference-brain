import { describe, expect, it } from 'vitest';

import { COMPUTE_ONS, EngineFactsSchema, PROCESSOR_WHYS, type BuildCompute } from '../../../api/engines';
import enginesWire from '../../../api/wire/engines.json';
import { engineFacts, withPlatform } from '../../../api/fixtureEngines';
import { loadScenario } from '../../../api/fixtureData';
import { createI18n } from '../../../i18n';
import { overview, type Build, type Row } from '../model';
import { primaryOf } from '../rowActions';
import { computeWhy, switchLabel } from '../words';

// The build that runs on the processor of a PC with a card says so and offers the build that would
// use the card (the self-test's S-08 and its tracker items): the words in both languages for every
// reason the library writes, the one button of the row, and what the fixture plays (`facts=cpubuild`).

async function llamaRow(cpuBuilds: boolean): Promise<Build> {
  const scenario = await loadScenario('ready');
  const product = withPlatform(scenario.product, 'linux');
  const facts = engineFacts(product, 'linux', false, true, cpuBuilds);
  const rows: Row[] = overview({ product, dashboard: scenario.dashboard, facts }).families.flatMap((family) => family.rows);
  const found = rows.find((row) => row.kind === 'build' && row.runtime.id === 'llama-cpp-b12359');
  if (found?.kind !== 'build') throw new Error('no llama.cpp build');
  return found;
}

describe('where a build runs', () => {
  it('is said for a build of the product that runs on the processor, and not asked of any other', async () => {
    const processor = await llamaRow(true);
    expect(processor.compute).toEqual({ on: 'processor', why: 'cpu_build', switch: { kind: 'cuda', variant: 'cuda-13.4', kept: false }, optional: null });
    // The row's one button is the switch, with the name of the build.
    expect(primaryOf(processor, 'linux', false)).toEqual({ kind: 'switch', reason: null });
    const english = createI18n('en');
    expect(switchLabel(english, processor.compute)).toBe('Switch to the CUDA build');
    expect(switchLabel(createI18n('de'), processor.compute)).toBe('Auf die CUDA-Variante wechseln');

    const plain = await llamaRow(false);
    expect(plain.compute).toBeNull();
    expect(primaryOf(plain, 'linux', false)).toBeNull();
  });

  it('offers to go back to the build the registration kept, in the words of a roll back (a switch to it would be refused)', () => {
    const english = createI18n('en');
    const kept: BuildCompute = { on: 'processor', why: 'cpu_build', switch: { kind: 'cuda', variant: 'cuda-13.4', kept: true }, optional: null };
    expect(switchLabel(english, kept)).toBe('Roll back to the CUDA build');
    expect(switchLabel(createI18n('de'), kept)).toBe('Zurück auf die CUDA-Variante');
    expect(switchLabel(english, { ...kept, switch: { kind: 'cuda', variant: 'cuda-13.4', kept: false } })).toBe('Switch to the CUDA build');
    // A kept build is told by the library; a document that says nothing of it is an install.
    const read = EngineFactsSchema.parse({ builds: [{ runtime_id: 'a', compute: { on: 'processor', switch: { kind: 'cuda', variant: 'cuda-13.4' } } }], backends: [] });
    expect(read.builds[0]?.compute?.switch?.kept).toBe(false);
  });

  it('reads the optional build of an AMD card, absent as none, and words its hint as offered and untested', () => {
    const read = EngineFactsSchema.parse({
      builds: [{ runtime_id: 'a', compute: { on: 'gpu', optional: { kind: 'rocm', variant: 'rocm-10.0' } } }, { runtime_id: 'b', compute: { on: 'gpu' } }],
      backends: [],
    });
    expect(read.builds[0]?.compute?.optional).toEqual({ kind: 'rocm', variant: 'rocm-10.0', kept: false });
    expect(read.builds[1]?.compute?.optional).toBeNull();
    expect(switchLabel(createI18n('en'), read.builds[0]?.compute ?? null, 'optional')).toBe('Switch to the ROCm build');
    expect(switchLabel(createI18n('en'), read.builds[1]?.compute ?? null, 'optional')).toBeNull();
    expect(createI18n('en').t('engines.compute.optInHint')).toContain('Offered, untested (no AMD hardware)');
    expect(createI18n('de').t('engines.compute.optInHint')).toContain('Angeboten, ungetestet (keine AMD-Hardware)');
  });

  it('has no button when the PC has nothing better to offer, and no line when the card is used', () => {
    const english = createI18n('en');
    const stuck: BuildCompute = { on: 'processor', why: 'missing_vulkan_loader', switch: null, optional: null };
    expect(switchLabel(english, stuck)).toBeNull();
    expect(computeWhy(english, stuck)).toContain('Vulkan library');
    const card: BuildCompute = { on: 'gpu', why: null, switch: null, optional: null };
    expect(computeWhy(english, card)).toBeNull();
    expect(switchLabel(english, card)).toBeNull();
    expect(computeWhy(english, null)).toBeNull();
    // A PC with no card has nothing to explain.
    expect(computeWhy(english, { on: 'processor', why: null, switch: null, optional: null })).toBeNull();
  });

  it('has a sentence in English and German for every reason the library writes, with no placeholder open', () => {
    const english = createI18n('en');
    const german = createI18n('de');
    for (const why of PROCESSOR_WHYS) {
      const compute: BuildCompute = { on: 'processor', why, switch: null, optional: null };
      const en = computeWhy(english, compute);
      const de = computeWhy(german, compute);
      expect(en, why).not.toBeNull();
      expect(de, why).not.toBeNull();
      expect(en, why).not.toMatch(/^engines\.|\{\w+\}/);
      expect(de, why).not.toMatch(/^engines\.|\{\w+\}/);
      expect(de, why).not.toBe(en);
    }
    expect(english.t('engines.compute.processor')).toBe('Runs on the processor here');
    expect(german.t('engines.compute.processor')).toBe('Läuft hier auf dem Prozessor');
  });

  it('reads what the library writes of it, whole, and a word it does not know as unknown', () => {
    for (const [name, document] of Object.entries(enginesWire)) {
      const read = EngineFactsSchema.parse(document);
      for (const build of read.builds) {
        const wire = document.builds.find((candidate) => candidate.runtime_id === build.runtime_id) as { compute?: unknown } | undefined;
        expect(build.compute === null, `${name}/${build.runtime_id}`).toBe(wire?.compute === undefined);
        if (build.compute !== null) {
          expect(COMPUTE_ONS as readonly string[]).toContain(build.compute.on);
          if (build.compute.why !== null) expect(PROCESSOR_WHYS as readonly string[], `${name}/${build.runtime_id}`).toContain(build.compute.why);
        }
      }
    }
    const odd = EngineFactsSchema.parse({
      builds: [{ runtime_id: 'a', compute: { on: 'cloud', why: 'a new word', switch: { kind: 'tpu', variant: 'x' } } }],
      backends: [],
    });
    expect(odd.builds[0]?.compute).toEqual({ on: 'unknown', why: 'unknown', switch: { kind: 'unknown', variant: 'x', kept: false }, optional: null });
  });
});
