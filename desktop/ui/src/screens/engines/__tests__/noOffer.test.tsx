import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { Pair, PurposeList } from '../../../api';
import { engineFacts } from '../../../api/fixtureEngines';
import { loadScenario } from '../../../api/fixtureData';
import { createI18n } from '../../../i18n';
import { I18nProvider } from '../../../i18n/react';
import { TooltipProvider } from '../../../components/ui/Tooltip';
import { pairsOfEngine } from '../../wizard/pairs';
import { overview, type Row } from '../model';
import { SidePanel } from '../SidePanel';

// PolyStrata and NInfer install by a button like the others, but the library offers no model for
// them: the side panel says so, and that a model for them is added by hand, before anyone installs
// one expecting a button that sets a model up. An engine with a model on offer says nothing of it.

/** The `ready` scenario with a recommendation of one llama.cpp pair, as the library makes for this PC. */
async function scenario(): Promise<Awaited<ReturnType<typeof loadScenario>>> {
  const loaded = await loadScenario('ready');
  const pair = { id: 'gpt-oss-20b', backend: 'llama-cpp' } as unknown as Pair;
  const lists = [{ top: pair, alternatives: [], by_engine: [] }] as unknown as PurposeList[];
  return { ...loaded, product: { ...loaded.product, pairs: { ...loaded.product.pairs, lists } } };
}

async function panel(language: 'en' | 'de', pick: (row: Row) => boolean, recommended = true): Promise<{ readonly html: string; readonly row: Row }> {
  const { product, dashboard } = recommended ? await scenario() : await loadScenario('ready');
  const view = overview({ product, dashboard, facts: engineFacts(product, 'linux', false) });
  const row = view.families.flatMap((family) => family.rows).find(pick);
  if (row === undefined) throw new Error('the scenario has no such engine row');
  const noop = (): void => undefined;
  const html = renderToStaticMarkup(
    <I18nProvider language={language}>
      <TooltipProvider>
        <SidePanel
          row={row}
          overview={view}
          product={product}
          family="Engine"
          engine="Engine"
          job={null}
          onOffers={null}
          onCheckNow={null}
          offersState={{ kind: 'idle' } as never}
          engineName={() => 'Engine'}
          onRepair={noop}
          onSwitch={noop}
          onCheckAgain={noop}
          onCancel={noop}
          onInstall={noop}
          onAdopt={noop}
          onRemove={noop}
          onMove={noop}
        />
      </TooltipProvider>
    </I18nProvider>,
  );
  return { html, row };
}

const backendOf = (row: Row): string => (row.kind === 'build' ? row.runtime.backend : row.backend);

describe('an engine with no model on offer', () => {
  it('says so in both languages, with where a model for it is added', async () => {
    for (const language of ['en', 'de'] as const) {
      const { html, row } = await panel(language, (candidate) => backendOf(candidate) === 'ninfer');
      const { product } = await scenario();
      expect(pairsOfEngine(product, backendOf(row))).toHaveLength(0);
      const t = createI18n(language).t;
      expect(html).toContain(t('engines.noOffer.title'));
      expect(html).toContain(t('engines.noOffer.body', { engine: 'Engine' }).replaceAll('"', '&quot;'));
    }
  });

  it('says nothing of it for an engine whose models are on offer', async () => {
    const { product } = await scenario();
    const offered = (candidate: Row): boolean => pairsOfEngine(product, backendOf(candidate)).length > 0;
    const { html } = await panel('en', offered);
    expect(html).not.toContain(createI18n('en').t('engines.noOffer.title'));
  });

  it('says nothing of it while the library has recommended nothing at all', async () => {
    const { html } = await panel('en', (candidate) => backendOf(candidate) === 'ninfer', false);
    expect(html).not.toContain(createI18n('en').t('engines.noOffer.title'));
  });
});
