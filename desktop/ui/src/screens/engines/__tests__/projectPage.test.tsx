import { renderToStaticMarkup } from 'react-dom/server';
import { MemoryRouter } from 'react-router';
import { describe, expect, it } from 'vitest';

import { engineFacts } from '../../../api/fixtureEngines';
import { loadScenario } from '../../../api/fixtureData';
import { I18nProvider } from '../../../i18n/react';
import { TooltipProvider } from '../../../components/ui/Tooltip';
import { BuildTable } from '../BuildTable';
import { overview } from '../model';

// The product names an engine's project page on its support row; the group row links it as a plain
// anchor (the navigation guard opens it in the system browser) and shows nothing where there is none.

async function table(language: 'en' | 'de'): Promise<string> {
  const loaded = await loadScenario('ready');
  const support = loaded.product.support.map((row) => ({ ...row, project_url: row.backend === 'llama-cpp' ? 'https://github.com/ggml-org/llama.cpp' : null }));
  const product = { ...loaded.product, support };
  const view = overview({ product, dashboard: loaded.dashboard, facts: engineFacts(product, 'linux', false) });
  const noop = (): void => undefined;
  return renderToStaticMarkup(
    <I18nProvider language={language}><TooltipProvider><MemoryRouter>
      <BuildTable overview={view} selected={null} jobOf={() => null} onSelect={noop} onPrimary={noop} onRollback={noop} onReinstall={noop} onCopyPath={noop} onRemove={noop} />
    </MemoryRouter></TooltipProvider></I18nProvider>,
  );
}

describe('the project page link of an engine', () => {
  it('links the engine that has one, with the engine in its name, and no other', async () => {
    const html = await table('en');
    expect(html.match(/href="https?:\/\//g)).toHaveLength(1);
    expect(html).toContain('href="https://github.com/ggml-org/llama.cpp"');
    expect(html).toContain('aria-label="Project page of llama.cpp"');
  });

  it('links every engine to its own model catalog even when the project URL is missing', async () => {
    const html = await table('en');
    for (const id of ['llama-cpp', 'strata', 'polystrata', 'ninfer', 'edge0', 'basalt', 'freetoken', 'vllm']) {
      expect(html).toContain(`href="/engines/${id}/models"`);
    }
  });

  it('says it in German', async () => {
    expect(await table('de')).toContain('aria-label="Projektseite von llama.cpp"');
  });
});
