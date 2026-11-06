import { describe, expect, it } from 'vitest';

import { createI18n } from '../../../i18n';
import { catalogFileName, exportCatalogAction, writtenPath } from '../catalogExport';
import { joinPath } from '../model';

// "Export the model list" in Settings → Diagnostics: the file the window names, the action it sends, and
// the path it reports.

describe('the name of the file', () => {
  it('is the date and the time to the second, in the catalog\'s format', () => {
    expect(catalogFileName(new Date(2026, 10, 3, 9, 5, 7))).toBe('inference-brain-models-20261103-090507.toml');
  });

  it('is new every second, so that an export never meets the file of an earlier one', () => {
    const first = catalogFileName(new Date(2026, 10, 3, 9, 5, 7));
    const second = catalogFileName(new Date(2026, 10, 3, 9, 5, 8));

    expect(first).not.toBe(second);
  });

  it('goes after the folder the person chose, with the folder\'s own separator', () => {
    const name = catalogFileName(new Date(2026, 0, 2, 3, 4, 5));

    expect(joinPath('/srv/exports', name)).toBe('/srv/exports/inference-brain-models-20260102-030405.toml');
    expect(joinPath('D:\\Exports', name)).toBe('D:\\Exports\\inference-brain-models-20260102-030405.toml');
  });
});

describe('the action', () => {
  it('exports the catalog to the path, and carries nothing else', () => {
    expect(exportCatalogAction('/tmp/models.toml')).toEqual({ action: 'export_catalog', destination: '/tmp/models.toml' });
  });
});

describe('the path the job wrote', () => {
  it('is the job\'s destination', () => {
    expect(writtenPath({ destination: '/tmp/written.toml' }, '/tmp/asked.toml')).toBe('/tmp/written.toml');
  });

  it.each([null, undefined, 'text', 3, {}, { destination: '' }, { destination: 4 }])('is the path that was asked for when the result is %j', (result) => {
    expect(writtenPath(result, '/tmp/asked.toml')).toBe('/tmp/asked.toml');
  });
});

describe('the words of the row', () => {
  it('say what the export holds and leaves out, in both languages', () => {
    const en = createI18n('en');
    const de = createI18n('de');

    expect(en.t('settings.general.catalog.title')).toBe('Export the model list');
    expect(de.t('settings.general.catalog.title')).toBe('Modellliste exportieren');
    expect([en.t('settings.general.catalog.action'), de.t('settings.general.catalog.action')]).toEqual(['Export…', 'Exportieren…']);
    // what the portable export really drops (`portable_export` of src/product/catalog.rs)
    expect(en.t('settings.general.catalog.hint')).toMatch(/environment values/);
    expect(en.t('settings.general.catalog.hint')).toMatch(/remote model references/);
    expect(de.t('settings.general.catalog.hint')).toMatch(/Umgebungswerte/);
    expect(de.t('settings.general.catalog.hint')).toMatch(/entfernte Modelle/);
  });
});
