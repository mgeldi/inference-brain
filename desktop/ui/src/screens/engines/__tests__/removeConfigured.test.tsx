import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import type { ReactNode } from 'react';

import type { JobSnapshot, ProductSnapshot } from '../../../api';
import { engineFacts, withConfigured, withPlatform } from '../../../api/fixtureEngines';
import { loadScenario } from '../../../api/fixtureData';
import { createI18n } from '../../../i18n';
import { I18nProvider } from '../../../i18n/react';
import { TooltipProvider } from '../../../components/ui/Tooltip';
import { BuildCard } from '../BuildCard';
import { overview, type Build, type Overview } from '../model';
import { removalOf } from '../rowActions';
import { removalRefusal } from '../removalWords';

// F13: an engine the configuration names itself is removable from the window. These tests hold the
// three things the page decides: what the entry is called and whether it is held back (`removalOf`),
// what the panel of such a build offers (`BuildCard`), and what a refusal the service made says in
// each language, with the rows it named (`removalRefusal`).

const noop = (): void => undefined;

function draw(node: ReactNode, language: 'en' | 'de'): string {
  return renderToStaticMarkup(
    <I18nProvider language={language}>
      <TooltipProvider>{node}</TooltipProvider>
    </I18nProvider>,
  );
}

/** A PC whose catalog defines its engines: every build is `configured`, some have models on them. */
async function scene(configured: boolean): Promise<{ product: ProductSnapshot; view: Overview }> {
  const loaded = await loadScenario('ready');
  const product = configured
    ? withConfigured(withPlatform(loaded.product, 'linux'), 'configured')
    : withPlatform(loaded.product, 'linux');
  const view = overview({ product, dashboard: loaded.dashboard, facts: engineFacts(product, 'linux', false) });
  return { product, view };
}

function buildOf(view: Overview, id: string): Build {
  const found = view.families
    .flatMap((family) => family.rows)
    .find((row) => row.kind === 'build' && row.runtime.id === id);
  if (found?.kind !== 'build') throw new Error(`no build ${id}`);
  return found;
}

/** The panel of `build`, as it stands in `language`. */
function panel(product: ProductSnapshot, build: Build, language: 'en' | 'de'): string {
  return draw(
    <BuildCard
      build={build}
      family="NInfer"
      product={product}
      job={null}
      onRepair={noop}
      onSwitch={noop}
      onCheckAgain={noop}
      onCancel={noop}
      onRemove={noop}
      sources={[]}
      onMove={noop}
    />,
    language,
  );
}

/** A failed removal job that carries `result` as its structured body. */
function job(result: JobSnapshot['result']): JobSnapshot {
  return {
    id: 'job-1',
    label: 'Remove runtime ninfer',
    stage: 'queued',
    status: 'failed',
    progress: null,
    downloaded_bytes: 0,
    total_bytes: null,
    message: '',
    log_path: '',
    error: 'the service said something, naming a path',
    result,
    setup: null,
  };
}

describe('the removal entry of a build of the configuration', () => {
  it('is called "Remove from configuration" and is not held back for the models this page counts', async () => {
    const { view } = await scene(true);
    const used = buildOf(view, 'llama-cpp');
    expect(used.models).toBeGreaterThan(0);
    expect(removalOf(used)).toEqual({ label: 'engines.action.removeConfigured', reason: null });
    expect(removalOf(buildOf(view, 'ninfer'))).toEqual({ label: 'engines.action.removeConfigured', reason: null });
  });

  it('keeps its old entry and its held-back reason for a build of the product', async () => {
    const { view } = await scene(false);
    const used = buildOf(view, 'llama-cpp-b12977');
    expect(used.models).toBeGreaterThan(0);
    expect(removalOf(used)).toEqual({ label: 'engines.action.remove', reason: 'engines.reason.removeInUse' });
    expect(removalOf(buildOf(view, 'ninfer-0.7.0'))).toEqual({ label: 'engines.action.remove', reason: null });
  });

  it('has the words of both languages', () => {
    expect(createI18n('en').t('engines.action.removeConfigured')).toBe('Remove from configuration…');
    expect(createI18n('de').t('engines.action.removeConfigured')).toBe('Aus der Konfiguration entfernen …');
  });
});

describe('the panel of a build of the configuration offers its removal', () => {
  it('says so in both languages, and says what stays', async () => {
    const { product, view } = await scene(true);
    const build = buildOf(view, 'ninfer');
    const english = panel(product, build, 'en');
    const german = panel(product, build, 'de');
    expect(english).toContain('Remove from configuration…');
    expect(english).toContain('Only the entry in the configuration goes. Its files are never touched.');
    expect(german).toContain('Aus der Konfiguration entfernen …');
    expect(german).toContain('Nur der Eintrag in der Konfiguration verschwindet. Die Dateien bleiben unberührt.');
  });

  it('is not offered for a build of the product, whose panel keeps its own actions', async () => {
    const { product, view } = await scene(false);
    const english = panel(product, buildOf(view, 'llama-cpp-b12977'), 'en');
    expect(english).not.toContain('Remove from configuration');
  });
});

describe('the refusal of a removal is the window’s own words', () => {
  const en = createI18n('en');
  const de = createI18n('de');

  it('names the rows the models run on, and says what to do next', () => {
    expect(removalRefusal(job({ error_code: 'runtime_in_use', models: ['alpha', 'beta'], total: 2 }), en)).toEqual({
      words: 'Models run on it: alpha, beta. Nothing was changed.',
      hint: 'A model moves to another engine on its own page (the Engine card), or is removed. Then this engine can go.',
    });
    expect(removalRefusal(job({ error_code: 'runtime_in_use', models: ['alpha'], total: 1 }), de)?.words).toBe(
      'Modelle laufen darauf: alpha. Nichts wurde geändert.',
    );
  });

  it('counts the rows the service left out, in the language of the window', () => {
    const many = { error_code: 'runtime_in_use', models: ['a', 'b', 'c', 'd', 'e'], total: 7 };
    expect(removalRefusal(job(many), en)?.words).toBe('Models run on it: a, b, c, d, e and 2 more. Nothing was changed.');
    expect(removalRefusal(job(many), de)?.words).toBe('Modelle laufen darauf: a, b, c, d, e und 2 weitere. Nichts wurde geändert.');
  });

  it('words every code the service carries for a removal, in both languages', () => {
    for (const code of ['configured_files', 'configured_in_overlay', 'configured_shadowed', 'configured_unreadable']) {
      const english = removalRefusal(job({ error_code: code }), en);
      const german = removalRefusal(job({ error_code: code }), de);
      expect(english?.words, code).toBeTruthy();
      expect(english?.words, code).not.toMatch(/\{/);
      expect(german?.words, code).not.toMatch(/\{/);
      expect(english?.hint, code).toBeNull();
      expect(german?.words, code).not.toBe(english?.words);
    }
    expect(removalRefusal(job({ error_code: 'configured_in_overlay' }), en)?.words).toContain('inference-brain.local.toml');
    expect(removalRefusal(job({ error_code: 'configured_shadowed' }), de)?.words).toContain('catalog.toml');
  });

  it('says nothing for a job that states no code this build has words for', () => {
    expect(removalRefusal(job(null), en)).toBeNull();
    expect(removalRefusal(job({ error_code: 'disk_full' }), en)).toBeNull();
    expect(removalRefusal(job({ error_code: 'runtime_in_use', models: 'not a list' }), en)).toBeNull();
    expect(removalRefusal({ ...job({ error_code: 'runtime_in_use', models: ['alpha'], total: 1 }), status: 'succeeded' }, en)).toBeNull();
    expect(removalRefusal(null, en)).toBeNull();
  });
});
