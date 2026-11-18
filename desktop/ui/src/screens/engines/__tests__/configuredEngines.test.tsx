import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { engineFacts, withConfigured, withPlatform } from '../../../api/fixtureEngines';
import { loadScenario } from '../../../api/fixtureData';
import type { ScenarioName } from '../../../api/fixtureOptions';
import { createI18n } from '../../../i18n';
import { I18nProvider } from '../../../i18n/react';
import { overview, type Build, type Overview, type Row } from '../model';
import { menuOf, primaryOf, repairByReinstall } from '../rowActions';
import { glyphOf } from '../EngineRow';
import { StatusCell } from '../StatusCell';
import { buildName, causeWords, modelFormatWords } from '../words';

// A PC whose catalog defines its engines itself: `[backends.*]` blocks, some of them set by the machine
// overlay, and no engine installed or adopted through the product. The product reports them as registered
// runtimes "from the configuration" (src/product/configured_runtimes.rs), and the Engines screen has to
// show them as the engines they are: installed, with their own version, never as "not installed".

async function scene(name: ScenarioName = 'ready') {
  const loaded = await loadScenario(name);
  const product = withConfigured(withPlatform(loaded.product, 'linux'), 'configured');
  const facts = engineFacts(product, 'linux', false);
  return { product, facts, view: overview({ product, dashboard: loaded.dashboard, facts }) };
}

function builds(view: Overview): Build[] {
  return view.families.flatMap((family) => family.rows).filter((row): row is Build => row.kind === 'build');
}

function build(view: Overview, id: string): Build {
  const found = builds(view).find((candidate) => candidate.runtime.id === id);
  if (found === undefined) throw new Error(`no build ${id}`);
  return found;
}

function draw(row: Row, language: 'en' | 'de'): string {
  return renderToStaticMarkup(
    <I18nProvider language={language}>
      <StatusCell row={row} system="linux" job={null} />
    </I18nProvider>,
  );
}

describe('the engines of a catalog written by hand are installed engines', () => {
  it('lists every family as installed, with no engine missing and the models counted on them', async () => {
    const { view } = await scene();
    expect(view.missing).toEqual([]);
    // Every family of such a catalog shows its builds. The only row that is not a build is the offer of
    // the tested version **beside** a family whose own build has no version to call its own (EN4) —
    // never an engine the head of the page would count as missing.
    const rows = view.families.flatMap((family) => family.rows);
    expect(rows.filter((row) => row.kind === 'build').length).toBe(9);
    expect(rows.every((row) => row.kind === 'build' || row.beside)).toBe(true);
    // In the order of the screen's groups: llama.cpp, Strata and PolyStrata, Edge0, Basalt, NInfer, vLLM, FreeToken.
    expect(builds(view).map((candidate) => candidate.runtime.id)).toEqual([
      'llama-cpp',
      'strata',
      'polystrata',
      'edge0',
      'basalt',
      'ninfer',
      'ninfer-gsq',
      'vllm',
      'freetoken',
    ]);
    expect(builds(view).every((candidate) => candidate.runtime.ownership === 'configured')).toBe(true);
    // Eight work and one has lost its program: the line says so instead of "No engine installed".
    expect(view.ready).toBe(8);
    expect(view.needRepair).toBe(1);
    expect(build(view, 'llama-cpp').models).toBeGreaterThan(0);
    expect(build(view, 'freetoken').models).toBeGreaterThan(0);
  });

  it('shows the head of the page with builds ready, never "No engine installed"', async () => {
    const { view } = await scene();
    const english = createI18n('en');
    expect(english.tn('engines.summary.ready', view.ready)).toBe('8 builds ready');
  });

  it('offers no update, no roll back and no removal over a block of the configuration', async () => {
    const { view } = await scene();
    for (const candidate of builds(view)) {
      expect(candidate.update).toBeNull();
      expect(menuOf(candidate)).toMatchObject({ rollback: 'adopted', managed: false, configured: true });
      expect(repairByReinstall(candidate)).toBe(false);
    }
    // A build is not asked to be "tested" by starting it: its own version is compared with the tested one.
    expect(primaryOf(build(view, 'llama-cpp'), 'linux', false)).toBeNull();
    // Nothing to repair from here: the engine is the owner's, so the row has no Repair button (it opens its panel when chosen).
    expect(primaryOf(build(view, 'vllm'), 'linux', false)).toBeNull();
  });

  it('names a program that is gone with its path', async () => {
    const { view } = await scene();
    const gone = build(view, 'vllm');
    expect(gone.status).toBe('broken');
    if (gone.health.state !== 'broken') throw new Error('broken');
    expect(causeWords(gone.health, createI18n('en'))).toBe('Program not found: /opt/engines/vllm-env/.venv/bin/vllm');
    expect(causeWords(gone.health, createI18n('de'))).toBe('Programm nicht gefunden: /opt/engines/vllm-env/.venv/bin/vllm');
  });

  it('goes by the name its owner gave it', async () => {
    const { view } = await scene();
    expect(buildName(build(view, 'ninfer-gsq').runtime, 'NInfer', createI18n('en'))).toBe('ninfer-gsq');
  });
});

describe('the glyph of a row is the health of its build', () => {
  it('is a check for a working build whether or not a model runs on it, a cross for a broken one, a ring where nobody knows', async () => {
    const { view, product, facts } = await scene();
    expect(glyphOf(build(view, 'llama-cpp'), null)).toBe('ready');
    expect(glyphOf(build(view, 'ninfer'), null)).toBe('ready');
    expect(build(view, 'ninfer').status).toBe('idle');
    expect(glyphOf(build(view, 'vllm'), null)).toBe('failed');
    // No facts at all (an older shell): the build is not known to work, and the ring says so.
    const unknown = overview({ product, dashboard: null, facts: null });
    expect(glyphOf(build(unknown, 'ninfer'), null)).toBe('stopped');
    expect(facts.builds.length).toBeGreaterThan(0);
  });

  it('keeps "in use" out of the glyph, so the header and the rows say the same', async () => {
    const { view } = await scene();
    const glyphs = builds(view).filter((candidate) => candidate.status !== 'broken').map((candidate) => glyphOf(candidate, null));
    expect(glyphs.length).toBe(view.ready);
    expect(new Set(glyphs)).toEqual(new Set(['ready']));
  });
});

describe('the configuration that could not be read', () => {
  it('is said by the overview when the facts carry the loader\u2019s refusal, and by nothing else', async () => {
    const loaded = await loadScenario('ready');
    const product = withConfigured(withPlatform(loaded.product, 'linux'), 'unreadable');
    const refused = overview({ product, dashboard: loaded.dashboard, facts: engineFacts(product, 'linux', false, true, false, true) });
    const fine = overview({ product, dashboard: loaded.dashboard, facts: engineFacts(product, 'linux', false) });
    expect(refused.configurationUnreadable).toBe(true);
    expect(fine.configurationUnreadable).toBe(false);
    // The list is not empty: the engines the catalog file names are there.
    expect(builds(refused).length).toBe(9);
    const english = createI18n('en');
    expect(english.t('engines.configUnreadable.lead')).toBe('The configuration could not be read in full.');
    expect(createI18n('de').t('engines.configUnreadable.lead')).toBe('Die Konfiguration ließ sich nicht vollständig lesen.');
  });
});

describe('the status of a build from the configuration', () => {
  it('says where it comes from and whether its version is the tested one, in both languages', async () => {
    const { view } = await scene();
    const same = draw(build(view, 'llama-cpp'), 'en');
    expect(same).toContain('From your configuration');
    expect(same).toContain('Same version as the tested one');
    expect(draw(build(view, 'llama-cpp'), 'de')).toContain('Aus der Konfiguration');
    expect(draw(build(view, 'llama-cpp'), 'de')).toContain('Dieselbe Version wie die getestete');
    const other = draw(build(view, 'strata'), 'en');
    expect(other).toContain('Inference Brain tested');
    expect(other).toContain('0.9.2');
    expect(other).not.toContain('Same version');
    expect(draw(build(view, 'strata'), 'de')).toContain('Inference Brain hat');
  });

  it('says nothing of the tested version for a build whose program is gone', async () => {
    const { view } = await scene();
    for (const language of ['en', 'de'] as const) {
      const gone = draw(build(view, 'vllm'), language);
      expect(gone).not.toContain(language === 'en' ? 'Same version' : 'Dieselbe Version');
      expect(gone).not.toContain(language === 'en' ? 'Inference Brain tested' : 'Inference Brain hat');
      expect(gone).toContain(language === 'en' ? 'From your configuration' : 'Aus der Konfiguration');
    }
  });

  it('says "version unknown" when no file states the version', async () => {
    const { view } = await scene();
    expect(draw(build(view, 'ninfer-gsq'), 'en')).toContain('Version unknown');
    expect(draw(build(view, 'ninfer-gsq'), 'de')).toContain('Version unbekannt');
    expect(build(view, 'ninfer-gsq').runtime.version).toBe('');
  });

  it('does not call the tested version "Tested:" on a row that would install it', async () => {
    const loaded = await loadScenario('empty');
    const product = withPlatform(loaded.product, 'linux');
    const facts = engineFacts(product, 'linux', false);
    const view = overview({ product, dashboard: loaded.dashboard, facts });
    const row = view.families.flatMap((family) => family.rows).find((candidate) => candidate.kind === 'missing' && candidate.backend === 'llama-cpp');
    if (row === undefined) throw new Error('llama.cpp is missing on an empty PC');
    const english = draw(row, 'en');
    expect(english).toContain('Installs version');
    expect(english).toContain('(tested)');
    expect(english).not.toContain('Tested:');
    expect(draw(row, 'de')).toContain('Installierbar: Version');
    expect(draw(row, 'de')).toContain('(getestet)');
  });
});

describe('what an engine reads is a code the window words', () => {
  it('has words in both languages for every code the support matrix carries, and shows a code it does not know as it is', async () => {
    const { product } = await scene();
    const codes = [...new Set(product.support.flatMap((entry) => entry.model_formats))];
    expect(codes.length).toBeGreaterThan(4);
    for (const code of codes) {
      const english = modelFormatWords(createI18n('en'), code);
      const german = modelFormatWords(createI18n('de'), code);
      expect(english, code).not.toBe(code);
      expect(german, code).not.toBe(code);
    }
    expect(modelFormatWords(createI18n('en'), 'hf_directory')).toBe('Hugging Face model directory or model reference');
    expect(modelFormatWords(createI18n('de'), 'hf_directory')).toBe('Hugging-Face-Modellordner oder Modellverweis');
    expect(modelFormatWords(createI18n('de'), 'gguf_pack')).toContain('Tokenizer');
    expect(modelFormatWords(createI18n('en'), 'a_new_format')).toBe('a_new_format');
  });
});
