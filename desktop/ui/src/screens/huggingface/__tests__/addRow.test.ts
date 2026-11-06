import { describe, expect, it } from 'vitest';

import type { ModelRow, ProductSnapshot } from '../../../api';
import { DownloadResultSchema } from '../../../api/huggingface';
import { loadScenario } from '../../../api/fixtureData';
import { addDownloaded, type WizardHost } from '../../../api/fixtureWizard';
import { addDraft } from '../model';

// T-09Q: a download asks the library to add its row (`add` of `download_model`) and reads how that
// went (`added`, `add_error` of the job's result). What the panel sends, what it reads, and what the
// fixture does at the end of a download are the same three things the library's tests pin
// (`src/product/service/hf/add_tests.rs`), here for the window's half.

async function machine(): Promise<ProductSnapshot> {
  return (await loadScenario('ready')).product;
}

const FILE = 'borealis-27b.gguf';

describe('the row a download asks the library to add', () => {
  it('is the file’s own name, an engine that reads it, the default memory and a key no row has', async () => {
    const product = await machine();
    const add = addDraft({ file: FILE, runtimes: product.runtimes, support: product.support, taken: new Set(['borealis-27b']) });
    expect(add).toMatchObject({ key: 'borealis-27b-2', display_name: 'borealis-27b', context: 32768, fields: {} });
    expect(add?.runtime_id).not.toBe('');
    expect(add?.backend).not.toBe('');
    // It is a draft without the file and the source: the library knows both once the file is in place.
    expect(Object.keys(add ?? {}).sort()).toEqual(['backend', 'context', 'display_name', 'fields', 'key', 'runtime_id']);
  });

  it('does not exist without an engine to write the row with', async () => {
    const product = await machine();
    expect(addDraft({ file: FILE, runtimes: [], support: product.support, taken: new Set() })).toBeNull();
  });
});

describe('the end of a download, as the window reads it', () => {
  const base = { repo: 'acme-labs/borealis-27b-it-GGUF', file: FILE, path: '~/models/x/borealis-27b.gguf', bytes: 1, sha256: 'a'.repeat(64), licence: 'mit' };

  it('states the row the library added', () => {
    const result = DownloadResultSchema.parse({ ...base, added: { key: 'borealis-27b-2', name: 'borealis-27b' } });
    expect(result.added).toEqual({ key: 'borealis-27b-2', name: 'borealis-27b' });
    expect(result.add_error).toBeNull();
  });

  it('states why the row was not written, with the file still in the models folder', () => {
    const result = DownloadResultSchema.parse({ ...base, add_error: 'the daemon runs another catalog now' });
    expect(result.added).toBeNull();
    expect(result.add_error).toBe('the daemon runs another catalog now');
  });

  it('states neither for a download that was not asked to add anything', () => {
    const result = DownloadResultSchema.parse(base);
    expect(result.added).toBeNull();
    expect(result.add_error).toBeNull();
  });
});

describe('the fixture adds the row the way the library does', () => {
  function host(models: readonly string[]) {
    let product = {
      catalog: { configured: true, models: models.map((key) => ({ key, display_name: key, backend: 'llama-cpp', runtime_id: 'r', artifact: '/x.gguf', model_ref: null, context: 4096, available: true, fields: {} })) },
      catalog_state: { state: 'present' },
    } as unknown as ProductSnapshot;
    const rows: ModelRow[] = [];
    const api: WizardHost = {
      product: () => product,
      setProduct: (next) => {
        product = next;
      },
      added: () => rows,
      addRow: (row) => {
        rows.push(row);
      },
      newJob: () => {
        throw new Error('adding a downloaded row is part of the download job, not a job of its own');
      },
      refusal: () => null,
    };
    return { api, keys: () => product.catalog.models.map((row) => row.key), rows };
  }

  it('writes the row for the file where it is, with the repository as its source', () => {
    const { api, keys, rows } = host(['other']);
    const added = addDownloaded(api, { key: 'borealis-27b', display_name: 'borealis-27b', backend: 'llama-cpp', runtime_id: 'r', context: 32768 }, 'acme-labs/borealis-27b-it-GGUF', '~/models/acme-labs/borealis-27b-it-GGUF/borealis-27b.gguf');
    expect(added).toEqual({ key: 'borealis-27b', name: 'borealis-27b' });
    expect(keys()).toEqual(['other', 'borealis-27b']);
    expect(rows).toHaveLength(1);
    expect(rows[0]).toMatchObject({ key: 'borealis-27b', model_ref: 'acme-labs/borealis-27b-it-GGUF', file: '~/models/acme-labs/borealis-27b-it-GGUF/borealis-27b.gguf' });
  });

  it('numbers a key a row has by now and replaces no row', () => {
    const { api, keys } = host(['borealis-27b', 'borealis-27b-2']);
    const added = addDownloaded(api, { key: 'borealis-27b', display_name: 'B', backend: 'llama-cpp', runtime_id: 'r', context: 4096 }, 'a/b', '/p.gguf');
    expect(added.key).toBe('borealis-27b-3');
    expect(keys()).toEqual(['borealis-27b', 'borealis-27b-2', 'borealis-27b-3']);
  });
});
