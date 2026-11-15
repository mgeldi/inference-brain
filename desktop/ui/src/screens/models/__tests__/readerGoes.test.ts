import { beforeEach, describe, expect, it } from 'vitest';

import type { ProductSnapshot } from '../../../api';
import { loadScenario } from '../../../api/fixtureData';
import { createI18n } from '../../../i18n';
import { readerGoes } from '../remove';

// The removal dialog says the model's picture reader goes with the model file when no other model
// uses it: only for a row that names one inside the models folder (`remove_files.rs` deletes that and
// nothing else), so the words are shown for such a row and for no other.

const KEY = 'aster-35b-a3b';
let product: ProductSnapshot;

/** The ready scenario's product with the fields of `KEY` replaced. */
function withFields(fields: Record<string, unknown>): ProductSnapshot {
  return { ...product, catalog: { ...product.catalog, models: product.catalog.models.map((row) => (row.key === KEY ? { ...row, fields } : row)) } };
}

beforeEach(async () => {
  product = (await loadScenario('ready')).product;
});

describe('the picture reader that goes with a model', () => {
  it('goes when the row names one in the models folder, by the key or by a raw argument', () => {
    expect(readerGoes(withFields({ mmproj: 'acme/mmproj-F16.gguf' }), KEY)).toBe(true);
    expect(readerGoes(withFields({ mmproj: `${product.paths.models}/acme/mmproj-F16.gguf` }), KEY)).toBe(true);
    expect(readerGoes(withFields({ args: ['--jinja', '--mmproj', 'acme/mmproj-F16.gguf'] }), KEY)).toBe(true);
    expect(readerGoes(withFields({ args: ['--mmproj=acme/mmproj-F16.gguf'] }), KEY)).toBe(true);
    expect(readerGoes(withFields({ args: ['-mm', 'mmproj.gguf'] }), KEY)).toBe(true);
  });

  it('stays where it lies outside the models folder, and a row that names none has none', () => {
    expect(readerGoes(withFields({ mmproj: '/elsewhere/mmproj-F16.gguf' }), KEY)).toBe(false);
    expect(readerGoes(withFields({ mmproj: 'C:\\Elsewhere\\mmproj.gguf' }), KEY)).toBe(false);
    expect(readerGoes(withFields({ args: ['--jinja'] }), KEY)).toBe(false);
    expect(readerGoes(withFields({}), KEY)).toBe(false);
    expect(readerGoes(withFields({ mmproj: 'x.gguf' }), 'no-such-model')).toBe(false);
    expect(readerGoes(null, KEY)).toBe(false);
  });

  it('is said in both languages, with the exception that another model may use it', () => {
    expect(createI18n('en').t('models.remove.deleteReader')).toBe('Its picture reader goes with it, unless another model uses it too.');
    expect(createI18n('de').t('models.remove.deleteReader')).toBe('Sein Bildleser wird mit gelöscht, es sei denn, ein anderes Modell nutzt ihn ebenfalls.');
  });
});
