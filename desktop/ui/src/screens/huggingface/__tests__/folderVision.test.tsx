import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { RepoHitSchema, SearchHitsSchema, type RepoHit } from '../../../api/huggingface';
import { searchHits } from '../../../api/fixtureHuggingFace';
import { loadScenario } from '../../../api/fixtureData';
import { I18nProvider } from '../../../i18n/react';
import { readsImages } from '../model';
import { Results } from '../Results';

// A released model folder holds its picture reader (`mmproj-BF16.gguf`) as one of its files, so the
// model reads images once the engine has its reader program. The listing says it (`vision` of
// `model_folder`); the result and the open folder carry the tag of a model that reads images, and a
// folder that does not say it, or an older shell that says nothing, carries none.

const Q3K = 'Edge0/Edge0-145B-q3k';

async function folders(): Promise<readonly RepoHit[]> {
  const ready = await loadScenario('ready');
  return SearchHitsSchema.parse(searchHits(ready.product, 'edge0')).repos.filter((repo) => repo.model_folder !== null);
}

function results(repos: readonly RepoHit[], language: 'en' | 'de'): string {
  return renderToStaticMarkup(
    <I18nProvider language={language}>
      <Results query="edge0" returnTo={null} repos={repos} gpuGb={32} ramGb={93} markGb={32} onOpen={() => undefined} />
    </I18nProvider>,
  );
}

/** The row of `repo` in a drawn list: its `<li>`. */
function rowOf(html: string, repo: string): string {
  const row = html.split('<li ').find((part) => part.includes(`title="${repo}"`));
  if (row === undefined) throw new Error(`no row for ${repo}`);
  return row;
}

describe('the wire word of a folder that holds the picture reader', () => {
  const base = { repo: 'a/b', downloads: 0, likes: 0, gated: false, licence: 'mit', files: [], fit: null, note: null, task: null, architecture: null };
  const folder = { engine: 'edge0', files: 69, bytes: 106_274_702_165 };

  it('is `vision` of `model_folder`: read as it is stated, and as none where a shell says nothing of it', () => {
    expect(RepoHitSchema.parse({ ...base, model_folder: { ...folder, vision: true } }).model_folder?.vision).toBe(true);
    expect(RepoHitSchema.parse({ ...base, model_folder: { ...folder, vision: false } }).model_folder?.vision).toBe(false);
    expect(RepoHitSchema.parse({ ...base, model_folder: folder }).model_folder?.vision).toBe(false);
    expect(RepoHitSchema.parse({ ...base, model_folder: { ...folder, vision: null } }).model_folder?.vision).toBe(false);
  });
});

describe('whether a repository reads images', () => {
  it('follows the files of an ordinary repository and the word of a folder, never a file listed beside a folder', async () => {
    const [q3k] = (await folders()).filter((repo) => repo.repo === Q3K);
    expect(q3k).toBeDefined();
    if (q3k === undefined || q3k.model_folder === null) return;
    expect(readsImages(q3k)).toBe(true);
    expect(readsImages({ ...q3k, model_folder: { ...q3k.model_folder, vision: false } })).toBe(false);
    const projector = { path: 'mmproj-BF16.gguf', quant: null, role: 'projector' as const, bytes: 1, sha256: null, parts: [] };
    expect(readsImages({ ...q3k, model_folder: { ...q3k.model_folder, vision: false }, files: [projector] })).toBe(false);
    expect(readsImages({ ...q3k, model_folder: null, files: [projector] })).toBe(true);
    expect(readsImages({ ...q3k, model_folder: null, files: [] })).toBe(false);
  });
});

describe('the result of a folder', () => {
  it('carries the Images tag beside the folder tag, in both languages, for every released folder', async () => {
    const repos = await folders();
    expect(repos.length).toBe(4);
    for (const [language, folderTag, imagesTag] of [['en', 'Edge0 folder', 'Images'], ['de', 'Edge0-Ordner', 'Bilder']] as const) {
      const html = results(repos, language);
      for (const repo of repos) {
        const row = rowOf(html, repo.repo);
        expect(row, `${repo.repo} ${language}`).toContain(`>${folderTag}<`);
        expect(row, `${repo.repo} ${language}`).toContain(`>${imagesTag}<`);
        // After the folder tag, before the licence: the order of the tags of any other result.
        expect(row.indexOf(`>${folderTag}<`)).toBeLessThan(row.indexOf(`>${imagesTag}<`));
      }
    }
  });

  it('has none for a folder that does not hold the reader, and the rest of its row is as before', async () => {
    const [q3k] = await folders();
    if (q3k === undefined || q3k.model_folder === null) throw new Error('the fixture hub lists no folder');
    const without: RepoHit = { ...q3k, model_folder: { ...q3k.model_folder, vision: false } };
    const html = results([without], 'en');
    expect(html).toContain('>Edge0 folder<');
    expect(html).not.toContain('>Images<');
    expect(html).not.toContain('role="img"');
  });
});
