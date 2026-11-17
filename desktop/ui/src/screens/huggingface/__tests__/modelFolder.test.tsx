import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { RepoHitSchema, SearchHitsSchema, type ModelFolder, type RepoHit } from '../../../api/huggingface';
import { searchHits } from '../../../api/fixtureHuggingFace';
import { loadScenario } from '../../../api/fixtureData';
import { createI18n } from '../../../i18n';
import { I18nProvider } from '../../../i18n/react';
import { isModelFolder, modelFiles, readsImages, repoFit, showsBar } from '../model';
import { OfferButton, OfferSummary } from '../Offer';
import { Results } from '../Results';
import type { HuggingFace } from '../useHuggingFace';
import { fitVerdict, folderSize, folderTag } from '../words';

// A repository that is one released model folder (Edge0's) is not a set of quants: the result says
// what it is and what the whole folder weighs, with the "Images" tag when the folder holds its picture
// reader (`folderVision.test.tsx`), no file to pick, no bar and no verdict made from one file's size. Its open page and its one button are `folderPage.test.tsx`; its run
// is `folderRun.test.tsx`. The repositories are the fixture hub's, which mirror the four released folders
// and an ordinary GGUF repository of the same maker.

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

describe('the wire shape of a model folder', () => {
  const base = { repo: 'a/b', downloads: 0, likes: 0, gated: false, licence: 'mit', files: [], fit: null, note: null, task: null, architecture: null };

  it('reads absent and null as no folder, and keeps what a folder states', () => {
    expect(RepoHitSchema.parse(base).model_folder).toBeNull();
    expect(RepoHitSchema.parse({ ...base, model_folder: null }).model_folder).toBeNull();
    const folder = {
      engine: 'edge0',
      files: 68,
      bytes: 105_367_159_157,
      setup: { pair: 'edge0-145b-q3k', label: 'Edge0 145B Q3_K', runs: null },
      revision: 'cf4c3d958db1edd15bd9bcfe3507327dd7b1008c',
      fit: { runs: true, basis: 'measured' },
      here_bytes: 1_500_000_000,
      need_bytes: 90_000_000_000,
      free_bytes: 1_200_000_000_000,
      block: { code: 'incomplete', file: 'latent_dense_q8.bin' },
      vision: true,
    };
    expect(RepoHitSchema.parse({ ...base, model_folder: folder }).model_folder).toEqual(folder);
  });

  it('reads an answer of a shell that says nothing of the download as a folder that is not ready to download', () => {
    const read = RepoHitSchema.parse({ ...base, model_folder: { engine: 'edge0', files: 20, bytes: 1 } }).model_folder;
    expect(read).toEqual({ engine: 'edge0', files: 20, bytes: 1, setup: null, revision: null, fit: null, here_bytes: 0, need_bytes: null, free_bytes: null, block: null, vision: false });
  });

  it('reads a basis or a block this build does not know as one it has no word for', () => {
    const read = RepoHitSchema.parse({ ...base, model_folder: { engine: 'edge0', files: 20, bytes: 1, fit: { runs: false, basis: 'guessed' }, block: { code: 'locked' } } }).model_folder;
    expect(read?.fit).toEqual({ runs: false, basis: 'unknown' });
    expect(read?.block).toEqual({ code: 'unknown', file: '' });
  });
});

describe('a result that is a model folder', () => {
  it('lists no file and no quant and nothing to pick; the folder itself says it holds a picture reader', async () => {
    const repos = (await edge0()).filter(isModelFolder);
    expect(repos.map((repo) => repo.repo).sort()).toEqual([NVFP4, 'Edge0/Edge0-120B-NVFP4', 'Edge0/Edge0-120B-q3k', Q3K].sort());
    for (const repo of repos) {
      expect(repo.files).toEqual([]);
      expect(repo.fit).toBeNull();
      expect(modelFiles(repo)).toEqual([]);
      // Every released folder holds the same picture reader (`mmproj-BF16.gguf`).
      expect(readsImages(repo)).toBe(true);
    }
    // The tag follows the folder's own word, not a file: a folder that does not say it holds a reader has none,
    // and a file listed beside it changes nothing.
    const q3k = await hit(Q3K);
    const projector = { path: 'mmproj-BF16.gguf', quant: null, role: 'projector' as const, bytes: 1, sha256: null, parts: [] };
    expect(readsImages({ ...q3k, model_folder: { ...folderOf(q3k), vision: false }, files: [projector] })).toBe(false);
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
    // The folder holds the picture reader: the tag of a model that reads images, once on each row.
    expect(english.match(/>Images</g)).toHaveLength(2);
    expect(results([q3k, nvfp4], 'de').match(/>Bilder</g)).toHaveLength(2);
    for (const html of [english, results([q3k, nvfp4], 'de')]) {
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
    return { ...repo, model_folder: { ...folderOf(repo), setup: { pair: 'edge0-145b-q3k', label: 'Edge0 145B Q3_K', runs }, fit: { runs, basis: 'measured' } } };
  };
  const estimated = async (runs: boolean | null): Promise<RepoHit> => {
    const repo = await hit(NVFP4);
    return { ...repo, model_folder: { ...folderOf(repo), fit: { runs, basis: 'estimated' } } };
  };

  it('is the shipped entry\'s own, measured, and an estimate from the listing for any other folder', async () => {
    expect(repoFit(await withSetup(true), 32, 93)).toMatchObject({ kind: 'folderYes', doesNotFit: false, file: null });
    expect(repoFit(await withSetup(false), 32, 93)).toMatchObject({ kind: 'folderNo', doesNotFit: true, file: null });
    expect(repoFit(await withSetup(null), 32, 93).kind).toBe('folderUnknown');
    // The NVFP4 folder has no entry: the library's rule, worked out from the listing, says it likely fits.
    expect(repoFit(await hit(NVFP4), 32, 93)).toMatchObject({ kind: 'folderLikely', doesNotFit: false, file: null });
    expect(repoFit(await estimated(false), 32, 93)).toMatchObject({ kind: 'folderUnlikely', doesNotFit: true });
    expect(repoFit(await estimated(null), 32, 93).kind).toBe('folderUnknown');
  });

  it('is the entry\'s own verdict for an answer without `fit`, and none where no entry sets the folder up', async () => {
    const shipped = await hit(Q3K);
    expect(repoFit({ ...shipped, model_folder: { ...folderOf(shipped), fit: null } }, 32, 93).kind).toBe('folderYes');
    const other = await hit(NVFP4);
    expect(repoFit({ ...other, model_folder: { ...folderOf(other), fit: null } }, 32, 93).kind).toBe('folderUnknown');
    expect(fitVerdict(repoFit({ ...other, model_folder: { ...folderOf(other), fit: null } }, 32, 93), de).label).toBe('Passform unbekannt');
  });

  it('is worded as the setup entry\'s check (measured) or the estimate (not measured), in both languages, and draws no bar', async () => {
    const yes = repoFit(await withSetup(true), 32, 93);
    const no = repoFit(await withSetup(false), 32, 93);
    expect(fitVerdict(yes, en)).toMatchObject({ tone: 'good', label: 'Folder fits this PC' });
    expect(fitVerdict(yes, de).label).toBe('Ordner passt auf diesen PC');
    expect(fitVerdict(no, en)).toMatchObject({ tone: 'no', label: 'Too big for this PC' });
    expect(fitVerdict(no, de).label).toBe('Zu groß für diesen PC');
    expect(fitVerdict(yes, en).detail).toContain('setup entry');
    const likely = repoFit(await estimated(true), 32, 93);
    const unlikely = repoFit(await estimated(false), 32, 93);
    expect(fitVerdict(likely, en)).toMatchObject({ tone: 'good', label: 'Likely fits this PC' });
    expect(fitVerdict(likely, de).label).toBe('Passt voraussichtlich auf diesen PC');
    expect(fitVerdict(unlikely, en)).toMatchObject({ tone: 'no', label: 'Likely does not fit this PC' });
    expect(fitVerdict(unlikely, de).label).toBe('Passt voraussichtlich nicht auf diesen PC');
    // The design's words of the estimate, and that it is not measured.
    expect(fitVerdict(likely, en).detail).toBe('Worked out from the folder’s file sizes by the rule of the memory check at the start, with the engine’s own memory as measured for the shipped model (context 131,072 tokens). Not measured on this PC.');
    expect(fitVerdict(likely, de).detail).toBe('Berechnet aus den Dateigrößen des Ordners nach der Regel der Speicherprüfung beim Start, mit dem eigenen Speicherbedarf der Engine, wie er für das mitgelieferte Modell gemessen wurde (Kontext 131.072 Token). Auf diesem PC nicht gemessen.');
    expect([yes, no, likely, unlikely, repoFit(await hit(NVFP4), 32, 93)].map(showsBar)).toEqual([false, false, false, false, false]);
    const ready = await loadScenario('ready');
    const [ordinary] = SearchHitsSchema.parse(searchHits(ready.product, 'aster')).repos;
    expect(ordinary).toBeDefined();
    if (ordinary !== undefined) expect(showsBar(repoFit(ordinary, 32, 93))).toBe(true);
  });

  it('is what the result of an estimated folder says in place of "Fit not known"', async () => {
    const repos = await edge0();
    for (const language of ['en', 'de'] as const) {
      const html = results(repos.filter((repo) => repo.repo === NVFP4), language);
      expect(html).toContain(language === 'en' ? 'Likely fits this PC' : 'Passt voraussichtlich auf diesen PC');
      expect(html).not.toContain(language === 'en' ? 'Fit not known' : 'Passform unbekannt');
    }
  });
});

describe('the offer of a model folder in a result', () => {
  it('offers no sentence and no button for a download of one file', async () => {
    const repo = await hit(Q3K);
    const html = renderToStaticMarkup(
      <I18nProvider language="en">
        <OfferSummary hf={{ open: repo, chosen: null, hasEngine: true, engine: null } as unknown as HuggingFace} id="x" />
        <OfferButton hf={{ open: repo, chosen: null, hasEngine: true, engine: null } as unknown as HuggingFace} describedBy="x" />
      </I18nProvider>,
    );
    expect(html).toBe('');
  });
});
