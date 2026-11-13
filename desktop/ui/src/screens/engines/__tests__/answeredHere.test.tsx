import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { engineFacts, withPlatform } from '../../../api/fixtureEngines';
import { loadScenario } from '../../../api/fixtureData';
import { I18nProvider } from '../../../i18n/react';
import { overview, type Build } from '../model';
import { StatusCell } from '../StatusCell';

// WIN-169 and WIN-183: an engine the product installed as the version it pins reads "Installation
// checked" (never "Untested"), and once a model answered on it on this PC the screen says that
// instead of "has not been confirmed here".

async function managedBuild(answered: boolean): Promise<Build> {
  const loaded = await loadScenario('ready');
  const base = withPlatform(loaded.product, 'windows');
  const product = { ...base, runtimes: base.runtimes.map((runtime) => ({ ...runtime, ownership: 'managed' as const })) };
  const facts = engineFacts(product, 'windows', false);
  const id = product.runtimes[0]?.id ?? '';
  const shaped = {
    ...facts,
    builds: facts.builds.map((build) => (build.runtime_id === id ? { ...build, verification: 'unverified' as const, answered_here: answered } : build)),
  };
  const view = overview({ product, dashboard: loaded.dashboard, facts: shaped });
  const found = view.families.flatMap((family) => family.rows).find((row): row is Build => row.kind === 'build' && row.runtime.id === id);
  if (found === undefined) throw new Error('no build');
  return found;
}

function draw(row: Build, language: 'en' | 'de'): string {
  return renderToStaticMarkup(
    <I18nProvider language={language}>
      <StatusCell row={row} system="windows" job={null} />
    </I18nProvider>,
  );
}

describe('the status of a build the product installed', () => {
  it('is "Installation checked" until a model answered on it here', async () => {
    const build = await managedBuild(false);
    expect(build.answeredHere).toBe(false);
    expect(draw(build, 'en')).toContain('Installation checked');
    expect(draw(build, 'en')).not.toContain('Untested');
  });

  it('says a model answered on this PC once the speed history holds one', async () => {
    const build = await managedBuild(true);
    expect(build.answeredHere).toBe(true);
    expect(draw(build, 'en')).toContain('A model answered on this PC');
    expect(draw(build, 'de')).toContain('Ein Modell hat auf diesem PC geantwortet');
  });
});
