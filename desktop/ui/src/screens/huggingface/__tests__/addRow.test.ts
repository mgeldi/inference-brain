import { describe, expect, it } from 'vitest';

import type { ModelRow, ProductSnapshot } from '../../../api';
import { DownloadResultSchema, SearchHitsSchema, type RepoHit } from '../../../api/huggingface';
import { loadScenario } from '../../../api/fixtureData';
import { addDownloaded, type WizardHost } from '../../../api/fixtureWizard';
import { createI18n } from '../../../i18n';
import { addDraft, BLOCK_KEY, blockOf, registerDraft, strataUnknown } from '../model';
import { RELEASE_GROUPS } from '../releaseModels';

// A download asks the library to add its row (`add` of `download_model`) and reads how that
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

  it('uses the named Basalt pack settings on download and when retrying registration', async () => {
    const product = await machine();
    const runtimes = product.runtimes.slice(0, 1).map((runtime) => ({ ...runtime, backend: 'basalt', version: '0.6.0' }));
    const file = 'Gemma-4-26B-A4B-it-NVFP4-F8.basalt';
    const input = { repo: 'jesdga/Gemma-4-Basalt', file, runtimes, support: [{ backend: 'basalt', model_formats: ['basalt_pack'] }], taken: new Set<string>() };
    const settings = { context: 8192, fields: { args: ['--kv', 'fp8', '--vision', 'dynamic'], capabilities: ['reasoning', 'vision'] } };
    expect(addDraft(input)).toMatchObject(settings);
    expect(registerDraft({ ...input, path: '/models/' + file })).toMatchObject(settings);
    expect(addDraft({ ...input, repo: 'other/Gemma-4-Basalt' })?.fields).toEqual({});
  });

  it('gives the long-context families enough memory for an agent program', () => {
    for (const { models } of RELEASE_GROUPS) {
      for (const model of models.filter(({ label }) => /^(Qwen4-35B-A3B|Mistral 5 Nano|Muse 1\.5)/.test(label) && !label.includes('STQ'))) {
        expect(model.defaults?.context, model.file).toBeGreaterThanOrEqual(65536);
      }
    }
  });

  it('does not exist without an engine to write the row with', async () => {
    const product = await machine();
    expect(addDraft({ file: FILE, runtimes: [], support: product.support, taken: new Set() })).toBeNull();
  });
});

// Found natively: in the wizard's Strata step a download was added to the first engine that reads
// GGUF (llama.cpp), and a file Strata cannot run was known only after the whole download.
describe('a download for the engine the person chose', () => {
  const strata = { id: 'strata', backend: 'strata', label: 'Strata', version: '0.1.57', program: 'p', runtime_dir: null, ownership: 'managed', source: null, integrity: null, previous: [] };
  const llama = { ...strata, id: 'llama-cpp', backend: 'llama-cpp', label: 'llama.cpp' };
  const runtimes = [llama, strata] as unknown as ProductSnapshot['runtimes'];
  const support = [
    { backend: 'llama-cpp', model_formats: ['gguf'] },
    { backend: 'strata', model_formats: ['gguf_pack'] },
  ];
  const repo = (architecture: string | null) => ({ repo: 'a/b', downloads: 0, likes: 0, gated: false, licence: 'mit', files: [], fit: null, model_folder: null, note: null, task: null, architecture }) as RepoHit;

  it('is added to that engine, and to the first reader without one', () => {
    expect(addDraft({ file: FILE, runtimes, support, taken: new Set(), engine: 'strata' })?.runtime_id).toBe('strata');
    expect(addDraft({ file: FILE, runtimes, support, taken: new Set() })?.runtime_id).toBe('llama-cpp');
    expect(registerDraft({ path: FILE, repo: 'a/b', runtimes, support, taken: new Set(), engine: 'strata' })?.backend).toBe('strata');
  });

  it('is refused before it starts when Strata cannot run the architecture the hub states', () => {
    const file = { path: FILE, quant: null, role: 'model', bytes: 1, sha256: 'a'.repeat(64), parts: [] } as unknown as RepoHit['files'][number];
    expect(blockOf(repo('qwen3'), file, true, 'strata')).toBe('strataOther');
    expect(blockOf(repo('qwen35moe'), file, true, 'strata')).toBe('strataOwnPath');
    expect(blockOf(repo('qwen4exp'), file, true, 'strata')).toBeNull();
    expect(blockOf(repo('muse-glimmer'), file, true, 'strata')).toBeNull();
    expect(blockOf(repo(null), { ...file, path: 'Qwen4-35B-A3B-Balanced-v3-abliterated.strata' }, true, 'strata')).toBe('strataQwen4Pack');
    const qwen4 = { ...repo('qwen4exp'), repo: 'unsloth/Qwen4-35B-A3B-GGUF' };
    expect(blockOf(qwen4, file, true, 'strata')).toBe('strataQwen4Gguf');
    const split = { ...file, path: 'Qwen4-35B-A3B-Heretic-UD-Q4_K_XL-00001-of-00002.gguf', parts: [file, { ...file, path: 'shard2.gguf' }] };
    expect(blockOf(qwen4, split, true, 'strata')).toBeNull();
    expect(blockOf(qwen4, file, true, 'llama-cpp')).toBeNull();
    expect(blockOf(repo(null), { ...file, path: 'Qwen4-35B-A3B-Compact.strata' }, true, 'strata')).toBe('strataQwen4Pack');
    expect(blockOf(repo('qwen3'), file, true, 'llama-cpp')).toBeNull();
    expect(blockOf(repo(null), file, true, 'strata')).toBeNull();
    expect(strataUnknown(repo(null), 'strata')).toBe(true);
    expect(strataUnknown(repo('qwen3'), 'strata')).toBe(false);
    for (const language of ['de', 'en'] as const) {
      const i18n = createI18n(language);
      for (const block of ['strataOther', 'strataOwnPath'] as const) expect(i18n.dynamic(BLOCK_KEY[block], { architecture: 'qwen3' })).toContain('qwen3');
      expect(i18n.t('hf.download.strataUnknown')).not.toBe('hf.download.strataUnknown');
    }
  });

  it('offers new FreeToken GGUF families and blocks known unsupported architectures', () => {
    for (const arch of ['gemma4', 'deepseek41', 'flint', 'ricursive', null]) {
      expect(blockOf(repo(arch), null, true, 'freetoken')).toBeNull();
    }
    expect(blockOf(repo('unknown'), null, true, 'freetoken')).toBe('freetokenArchitecture');
  });

  it('reads the architecture of the listing, and none from an older shell', () => {
    const parsed = SearchHitsSchema.parse({ query: 'q', repos: [{ repo: 'a/b', architecture: 'qwen4exp' }, { repo: 'c/d' }], token_credential: 't' });
    expect(parsed.repos.map((hit) => hit.architecture)).toEqual(['qwen4exp', null]);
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
