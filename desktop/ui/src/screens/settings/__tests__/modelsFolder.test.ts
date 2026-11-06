import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../../api/fixtureData';
import { middleTruncate } from '../../../lib/pathText';
import { isAbsolutePath, modelsFolderOf } from '../defaultModels';

// The models folder of Settings → General (F11): the row shows the path the product resolves — the
// same one its "Open" takes a person to — and cuts a long one in the middle, so the folder name at
// the end stays readable.

const ROOT = { paths: { models: '/home/user/.local/share/inference-brain/models' }, catalog: { settings: {} } };

function snapshot(settings: Record<string, unknown>): never {
  return { ...ROOT, catalog: { settings } } as never;
}

describe('the models folder a row shows', () => {
  it('is the models folder of the data root when the catalog names no absolute place', async () => {
    const product = (await loadScenario('ready')).product;
    expect(modelsFolderOf(product)).toBe(product.paths.models);
    expect(product.paths.models).toBe('~/.local/share/inference-brain/models');
  });

  it('is the absolute `model_dir` of the catalog when it has one, spelled the Unix way and the Windows way', () => {
    for (const dir of ['/media/models', 'D:\\Models', 'C:/Models', '\\\\server\\share\\models']) {
      expect(modelsFolderOf(snapshot({ model_dir: dir })), dir).toBe(dir);
    }
  });

  it('is the folder of the data root for a relative, blank, `~` or unreadable `model_dir`, and nothing before the first snapshot', () => {
    for (const value of ['models', '', '~/models', '   ', 7]) {
      expect(modelsFolderOf(snapshot({ model_dir: value })), JSON.stringify(value)).toBe(ROOT.paths.models);
    }
    expect(modelsFolderOf(snapshot({}))).toBe(ROOT.paths.models);
    expect(modelsFolderOf(null)).toBeNull();
  });

  it('reads a path from its root and never from a `~`', () => {
    expect(isAbsolutePath('/x')).toBe(true);
    expect(isAbsolutePath('~/x')).toBe(false);
    expect(isAbsolutePath('x:/y')).toBe(true);
    expect(isAbsolutePath('x:\\y')).toBe(true);
    expect(isAbsolutePath('models')).toBe(false);
  });

  it('keeps the start and the end of a long path, marks the cut, and leaves a short path alone', () => {
    const long = '/home/user/.local/share/inference-brain/models';
    expect(middleTruncate(long, 10)).toBe('/home/user…ain/models');
    expect(middleTruncate(long, 10).length).toBeLessThan(long.length);
    // The tooltip keeps the whole path; a path that fits the two edges is shown as it is.
    expect(middleTruncate('models', 10)).toBe('models');
    expect(middleTruncate('1234567890xy1234567890', 10)).toBe('1234567890…1234567890');
    expect(middleTruncate('12345678901234567890', 10)).toBe('12345678901234567890');
  });
});
