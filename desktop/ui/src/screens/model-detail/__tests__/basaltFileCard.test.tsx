import { renderToStaticMarkup } from 'react-dom/server';
import { expect, it } from 'vitest';
import { loadScenario } from '../../../api/fixtureData';
import { I18nProvider } from '../../../i18n/react';
import { FileCard } from '../FileCard';

it('shows the Basalt requirement for an existing download using its recorded Hub source', async () => {
  const { dashboard } = await loadScenario('ready');
  const template = dashboard?.models.models[0];
  if (!template) throw new Error('fixture needs a model');
  const pack = {
    ...template, backend_kind: 'basalt', file: 'renamed.basalt', model_ref: null,
    source: { repo: 'ykarout/Inkling-2-Mini-Uncensored-Basalt', revision: null, sha256: [],
      files: ['Inkling-2-Mini-Uncensored-NVFP4-MX8-DFlash2.basalt'] },
  };
  const render = (row: typeof pack) => renderToStaticMarkup(<I18nProvider language="de"><FileCard row={row} /></I18nProvider>);
  expect(render(pack)).toContain('kompatibel mit Basalt ab 0.6.0');
  expect(render({ ...pack, source: { ...pack.source, repo: 'community/other' } })).not.toContain('kompatibel mit Basalt');
});
