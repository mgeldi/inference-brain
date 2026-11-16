import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { RepoHitSchema, SearchHitsSchema, type ModelFolder, type RepoHit } from '../../../api/huggingface';
import { searchHits } from '../../../api/fixtureHuggingFace';
import { loadScenario } from '../../../api/fixtureData';
import { createI18n } from '../../../i18n';
import { I18nProvider } from '../../../i18n/react';
import { isModelFolder, modelFiles, readsImages, repoFit, showsBar } from '../model';
import { OfferButton, OfferSummary } from '../Offer';
import { RepoDetail } from '../RepoDetail';
import { Results } from '../Results';
import type { HuggingFace } from '../useHuggingFace';
import { fitVerdict, folderHow, folderSize, folderTag } from '../words';

// A repository that is one released model folder (Edge0's) is not a set of quants: the result says
// what it is and what the whole folder weighs, with no "Images" tag, no file to pick, no bar and no
// verdict made from one file's size; its open page says how it is added and offers no download. The
// repositories are the fixture hub's, which mirror the four released folders and an ordinary GGUF
// repository of the same maker.

const Q3K = 'Edge0/Edge0-145B-q3k';
const NVFP4 = 'Edge0/Edge0-145B-NVFP4';
const en = createI18n('en');
const de = createI18n('de');

async function edge0(): Promise<readonly RepoHit[]> {
  const ready = await loadScenario('ready');
  return SearchHitsSchema.parse(searchHits(ready.product, 'edge0')).repos;
}

/** The folder a repository is, or the failure of a test whose fixture lacks it. */
function folderOf(repo: RepoHit): ModelFolder {
  if (repo.model_folder === null) throw new Error(`${repo.repo} is no model folder`);
  return repo.model_folder;
}

async function hit(name: string): Promise<RepoHit> {
  const found = (await edge0()).find((repo) => repo.repo === name);
  if (found === undefined) throw new Error(`the fixture hub has no ${name}`);
  return found;
}

function results(repos: readonly RepoHit[], language: 'en' | 'de'): string {
  return renderToStaticMarkup(
    <I18nProvider language={language}>
      <Results query="edge0" returnTo={null} repos={repos} gpuGb={32} ramGb={93} markGb={32} onOpen={() => undefined} />
    </I18nProvider>,
  );
}

/** The panel's state with `repo` open and nothing chosen, as far as the open page and the offer read it. */
function opened(repo: RepoHit): HuggingFace {
  return { open: repo, chosen: null, startWords: null, hasEngine: true, engine: null, closeRepo: () => undefined } as unknown as HuggingFace;
}

function detail(repo: RepoHit, language: 'en' | 'de'): string {
  return renderToStaticMarkup(
    <I18nProvider language={language}>
      <RepoDetail repo={repo} hf={opened(repo)} offer="inline" />
    </I18nProvider>,
  );
}

describe('the wire shape of a model folder', () => {
  it('reads absent and null as no folder, and keeps what a folder states', () => {
    const base = { repo: 'a/b', downloads: 0, likes: 0, gated: false, licence: 'mit', files: [], fit: null, note: null, task: null, architecture: null };
    expect(RepoHitSchema.parse(base).model_folder).toBeNull();
    expect(RepoHitSchema.parse({ ...base, model_folder: null }).model_folder).toBeNull();
    const folder = { engine: 'edge0', files: 68, bytes: 105_367_159_157, setup: { pair: 'edge0-145b-q3k', label: 'Edge0 145B Q3_K', runs: null } };
    expect(RepoHitSchema.parse({ ...base, model_folder: folder }).model_folder).toEqual(folder);
    expect(RepoHitSchema.parse({ ...base, model_folder: { engine: 'edge0', files: 20, bytes: 1 } }).model_folder?.setup).toBeNull();
  });
});

describe('a result that is a model folder', () => {
  it('lists no file and no quant, so no "Images" tag and nothing to pick', async () => {
    const repos = (await edge0()).filter(isModelFolder);
    expect(repos.map((repo) => repo.repo).sort()).toEqual([NVFP4, 'Edge0/Edge0-120B-NVFP4', 'Edge0/Edge0-120B-q3k', Q3K].sort());
    for (const repo of repos) {
      expect(repo.files).toEqual([]);
      expect(repo.fit).toBeNull();
      expect(modelFiles(repo)).toEqual([]);
      expect(readsImages(repo)).toBe(false);
    }
    // A picture reader beside the files is still no reading of images for a folder.
    const projector = { path: 'mmproj-BF16.gguf', quant: null, role: 'projector' as const, bytes: 1, sha256: null, parts: [] };
    expect(readsImages({ ...(await hit(Q3K)), files: [projector] })).toBe(false);
  });

  it('says what it is and what the whole folder weighs, in both languages', async () => {
    const q3k = await hit(Q3K);
    const nvfp4 = await hit(NVFP4);
    expect(folderTag(folderOf(q3k), en)).toBe('Edge0 folder');
    expect(folderTag(folderOf(q3k), de)).toBe('Edge0-Ordner');
    // The sum of the files the folder's download takes: the 98.1 GB the setup entry states.
    expect(folderSize(folderOf(q3k), en)).toBe('98.1\u00a0GB in 68 files');
    expect(folderSize(folderOf(q3k), de)).toBe('98,1\u00a0GB in 68 Dateien');
    expect(folderSize(folderOf(nvfp4), en)).toBe('105\u00a0GB in 20 files');
    const english = results([q3k, nvfp4], 'en');
    expect(english).toContain('>Edge0 folder<');
    expect(english).toContain('98.1\u00a0GB in 68 files');
    expect(english).toContain('105\u00a0GB in 20 files');
    expect(results([q3k, nvfp4], 'de')).toContain('>Edge0-Ordner<');
    for (const html of [english, results([q3k, nvfp4], 'de')]) {
      expect(html).not.toContain('>Images<');
      expect(html).not.toContain('>Bilder<');
      expect(html).not.toContain('model-skeleton');
      expect(html).not.toContain('role="img"');
    }
  });

  it('keeps the whole licence for the tip of a tag that is cut', async () => {
    const html = results([await hit(Q3K)], 'en');
    expect(html).toContain('title="The licence the author states on the model page: other: edge0-community-model-1.0"');
    expect(results([await hit(Q3K)], 'de')).toContain('Die Lizenz, die der Autor auf der Modellseite nennt: other: edge0-community-model-1.0');
  });
});

describe('the verdict of a model folder', () => {
  const withSetup = async (runs: boolean | null): Promise<RepoHit> => {
    const repo = await hit(Q3K);
    return { ...repo, model_folder: { ...folderOf(repo), setup: { pair: 'edge0-145b-q3k', label: 'Edge0 145B Q3_K', runs } } };
  };

  it('is the shipped entry\'s own, and none where no entry sets the folder up', async () => {
    expect(repoFit(await withSetup(true), 32, 93)).toMatchObject({ kind: 'folderYes', doesNotFit: false, file: null });
    expect(repoFit(await withSetup(false), 32, 93)).toMatchObject({ kind: 'folderNo', doesNotFit: true, file: null });
    expect(repoFit(await withSetup(null), 32, 93).kind).toBe('folderUnknown');
    // The NVFP4 folder has no entry: the established "fit not known", never a verdict from a file's size.
    const nvfp4 = await hit(NVFP4);
    expect(repoFit(nvfp4, 32, 93).kind).toBe('folderUnknown');
    expect(fitVerdict(repoFit(nvfp4, 32, 93), en)).toMatchObject({ tone: 'idle', label: 'Fit not known' });
    expect(fitVerdict(repoFit(nvfp4, 32, 93), de).label).toBe('Passform unbekannt');
  });

  it('is worded as the setup entry\'s check, in both languages, and draws no bar', async () => {
    const yes = repoFit(await withSetup(true), 32, 93);
    const no = repoFit(await withSetup(false), 32, 93);
    expect(fitVerdict(yes, en)).toMatchObject({ tone: 'good', label: 'Folder fits this PC' });
    expect(fitVerdict(yes, de).label).toBe('Ordner passt auf diesen PC');
    expect(fitVerdict(no, en)).toMatchObject({ tone: 'no', label: 'Too big for this PC' });
    expect(fitVerdict(no, de).label).toBe('Zu groß für diesen PC');
    expect(fitVerdict(yes, en).detail).toContain('setup entry');
    expect([yes, no, repoFit(await hit(NVFP4), 32, 93)].map(showsBar)).toEqual([false, false, false]);
    const ready = await loadScenario('ready');
    const [ordinary] = SearchHitsSchema.parse(searchHits(ready.product, 'aster')).repos;
    expect(ordinary).toBeDefined();
    if (ordinary !== undefined) expect(showsBar(repoFit(ordinary, 32, 93))).toBe(true);
  });
});

describe('the open page of a model folder', () => {
  it('says how the folder is added, and names the setup entry where there is one', async () => {
    const folder = folderOf(await hit(Q3K));
    expect(folderHow(folder, en)).toBe(
      'This is a model folder for the Edge0 engine, not a model file, so nothing is downloaded here: press “Set up” on “Edge0 145B Q3_K” under Models, Suitable for this PC, or, if the folder is already on this PC, add it with “Add model”, then “On this PC”.',
    );
    expect(folderHow(folder, de)).toContain('bei „Edge0 145B Q3_K“ unter Modelle, Passend für diesen PC, „Einrichten“ drücken');
    expect(folderHow(folder, de)).toContain('„Modell hinzufügen“, dann „Auf diesem PC“');
    // No shipped entry sets NVFP4 up: only the folder already on this PC can be added.
    const other = folderOf(await hit(NVFP4));
    expect(folderHow(other, en)).toBe(
      'This is a model folder for the Edge0 engine, not a model file, so nothing is downloaded here: if the folder is already on this PC, add it with “Add model”, then “On this PC”.',
    );
    expect(folderHow(other, de)).not.toContain('Einrichten');
  });

  it('shows the folder in place of the versions, and neither a download nor a "Images" tag', async () => {
    for (const name of [Q3K, NVFP4]) {
      const repo = await hit(name);
      for (const language of ['en', 'de'] as const) {
        const html = detail(repo, language);
        expect(html).toContain(language === 'en' ? 'Model folder' : 'Modellordner');
        expect(html).toContain(language === 'en' ? 'Edge0 folder' : 'Edge0-Ordner');
        expect(html).toContain(language === 'en' ? 'not a model file' : 'keine Modelldatei');
        expect(html).not.toContain(language === 'en' ? 'Version (quant)' : 'Version (Quant)');
        expect(html).not.toContain('model-skeleton');
        expect(html).not.toContain('>Images<');
        expect(html).not.toContain('>Bilder<');
        expect(html).not.toContain(language === 'en' ? 'Download' : 'herunterladen');
      }
    }
  });

  it('offers no sentence and no button for a download', async () => {
    const repo = await hit(Q3K);
    const html = renderToStaticMarkup(
      <I18nProvider language="en">
        <OfferSummary hf={opened(repo)} id="x" />
        <OfferButton hf={opened(repo)} describedBy="x" />
      </I18nProvider>,
    );
    expect(html).toBe('');
  });
});
