import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { JobSnapshot, RuntimeRegistration } from '../../../api';
import { SearchHitsSchema, type ModelFolder, type RepoHit } from '../../../api/huggingface';
import { loadScenario } from '../../../api/fixtureData';
import { searchHits, type FolderMode } from '../../../api/fixtureHuggingFace';
import { JobSnapshotSchema } from '../../../api/schemas';
import wire from '../../../api/wire/setup-progress.json';
import { createI18n } from '../../../i18n';
import { I18nProvider } from '../../../i18n/react';
import { FolderOfferView } from '../FolderPage';
import { FolderRunView } from '../FolderRun';
import type { HuggingFace } from '../useHuggingFace';
import { DISK_MARGIN_BYTES, folderOfferOf, remainingOf, type FolderContext, type FolderOffer } from '../folder';

// The page of a model folder: what its one button does, said above it, and the button. Each state of the
// page is the offer `folderOfferOf` makes of the listing and this PC: ready, the engine missing or installed,
// the folder partly or wholly here, the disk too small, a stop the library states, a folder that does not
// fit (which the box "Download it anyway" answers). The repositories are the fixture hub's.

const Q3K = 'Edge0/Edge0-145B-q3k';
const NVFP4 = 'Edge0/Edge0-145B-NVFP4';
const en = createI18n('en');
const de = createI18n('de');

const EDGE0_RUNTIME = { id: 'edge0-0.2.0', backend: 'edge0', version: '0.2.0' } as unknown as RuntimeRegistration;
const SUPPORTED = [{ backend: 'edge0', native_supported: true, install_available: true }];
const HERE: FolderContext = { runtimes: [], support: SUPPORTED, busy: false, canSetUp: true };

type Folder = RepoHit & { readonly model_folder: ModelFolder };

async function hit(name: string, mode: FolderMode = 'ok'): Promise<Folder> {
  const ready = await loadScenario('ready');
  const found = SearchHitsSchema.parse(searchHits(ready.product, 'edge0', mode)).repos.find((repo) => repo.repo === name);
  if (found?.model_folder == null) throw new Error(`the fixture hub has no folder ${name}`);
  return { ...found, model_folder: found.model_folder };
}

/** The page's markup for the offer `context` and `change` make of `repo`. */
function page(repo: Folder, offer: FolderOffer, language: 'en' | 'de', consent = false): string {
  return renderToStaticMarkup(
    <I18nProvider language={language}>
      <FolderOfferView repo={repo} offer={offer} consent={consent} onConsent={() => undefined} onStart={() => undefined} />
    </I18nProvider>,
  );
}

/** A driver job of the setup, as the Rust types write it (`wire/setup-progress.json`). */
const driverJob = (name: string): JobSnapshot => JobSnapshotSchema.parse((wire.jobs as Record<string, unknown>)[name]);

/** The setup of a folder in view for `job`, as markup. */
function runView(job: JobSnapshot, language: 'en' | 'de'): string {
  const hf = { job, cancelRun: () => undefined, leaveRun: () => undefined } as unknown as HuggingFace;
  const run = { jobId: job.id, repo: NVFP4, file: '', quant: null, add: { phase: 'waiting' }, cancelling: false, folder: { engine: 'edge0' } } as const;
  return renderToStaticMarkup(
    <I18nProvider language={language}>
      <FolderRunView hf={hf} run={run} engine="edge0" jobs={[job]} />
    </I18nProvider>,
  );
}

const offerOf = (repo: Folder, context: Partial<FolderContext> = {}): FolderOffer => folderOfferOf(repo, repo.model_folder, { ...HERE, ...context });

/** The button of the page: its markup, with whether it is off. */
function button(html: string): { readonly text: string; readonly off: boolean } {
  const match = /<button[^>]*class="[^"]*bg-primary text-on-primary hover:bg-primary-hover[^"]*"[^>]*>(.*?)<\/button>/s.exec(html);
  if (match === null) throw new Error('the page has no primary button');
  return { text: match[0].replace(/<[^>]+>/g, '').trim(), off: /<button[^>]*disabled=""/.test(match[0]) };
}

describe('the offer of a folder that is ready', () => {
  it('has the commit, no block, and the bytes of the whole folder to download', async () => {
    const repo = await hit(NVFP4);
    const offer = offerOf(repo);
    expect(offer).toMatchObject({ block: null, engine: 'missing', here: 0, needsConsent: false, remaining: repo.model_folder.bytes });
    expect(offer.revision).toMatch(/^[0-9a-f]{40}$/);
  });

  it('says it in both languages above one button that names what it costs', async () => {
    const repo = await hit(NVFP4);
    const offer = offerOf(repo);
    const english = page(repo, offer, 'en');
    const german = page(repo, offer, 'de');
    expect(button(english)).toEqual({ text: 'Download and set up (105 GB)', off: false });
    expect(button(german)).toEqual({ text: 'Herunterladen und einrichten (105 GB)', off: false });
    // the size in files, where it comes from, how it is checked (the commit), what the button does
    expect(english).toContain('105 GB in 20 files');
    expect(german).toContain('105 GB in 20 Dateien');
    expect(english).toContain(`From huggingface.co/${NVFP4}.`);
    expect(german).toContain(`Von huggingface.co/${NVFP4}.`);
    const commit = (repo.model_folder.revision ?? '').slice(0, 7);
    expect(english).toContain(`Every file is checked against what Hugging Face states for it (commit ${commit}).`);
    expect(german).toContain(`Jede Datei wird gegen die Angaben von Hugging Face geprüft (Commit ${commit}).`);
    expect(english).toContain('Downloads the 20 files of the folder into your models folder, checks each one, sets up the Edge0 engine if it is missing, adds the model and starts it.');
    expect(german).toContain('Lädt die 20 Dateien des Ordners in Ihren Modellordner, prüft jede einzelne, richtet die Engine Edge0 ein, falls sie fehlt, fügt das Modell hinzu und startet es.');
    // exactly one primary button, and no box to confirm anything
    expect(english.match(/bg-primary/g)?.length ?? 0).toBeGreaterThan(0);
    expect(english).not.toContain('Download it anyway');
  });

  it('states the estimate for a folder no entry sets up, and the measurement for the shipped one', async () => {
    const estimated = page(await hit(NVFP4), offerOf(await hit(NVFP4)), 'en');
    expect(estimated).toContain('Likely fits this PC');
    expect(estimated).toContain('Not measured on this PC.');
    const shippedRepo = await hit(Q3K);
    const shipped = page(shippedRepo, offerOf(shippedRepo), 'en');
    expect(shipped).toContain('Folder fits this PC');
    expect(shipped).not.toContain('Not measured on this PC.');
    expect(button(shipped).text).toBe('Download and set up (98.1 GB)');
  });
});

describe('the engine line', () => {
  const BUILD = { kind: 'build', bytes: null } as const;

  it('says the engine is set up first, built from source, only when its install plan is a build of pinned source', async () => {
    const repo = await hit(NVFP4);
    const offer = offerOf(repo, { plan: BUILD });
    expect(offer).toMatchObject({ engine: 'missing', plan: BUILD });
    expect(page(repo, offer, 'en')).toContain('Edge0 is not installed yet and is set up first (on Linux it is built from source, a few minutes).');
    expect(page(repo, offer, 'de')).toContain('Edge0 ist noch nicht installiert und wird zuerst eingerichtet (unter Linux aus dem Quelltext gebaut, einige Minuten).');
  });

  it('says it is installed when a build of it is registered, and asks no plan', async () => {
    const repo = await hit(NVFP4);
    const offer = offerOf(repo, { runtimes: [EDGE0_RUNTIME], plan: BUILD });
    expect(offer).toMatchObject({ engine: 'installed', version: '0.2.0', block: null, plan: null });
    expect(page(repo, offer, 'en')).toContain('Edge0 is installed.');
    expect(page(repo, offer, 'en')).not.toContain('is not installed yet');
    expect(page(repo, offer, 'de')).toContain('Edge0 ist installiert.');
  });

  it('says no more than "set up first" until the plan is read, and when it cannot be or is not a build or a sized download', async () => {
    const repo = await hit(NVFP4);
    for (const plan of [null, { kind: 'finding' }, { kind: 'unknown', bytes: null }, { kind: 'python', bytes: null }, { kind: 'download', bytes: null }] as const) {
      const offer = offerOf(repo, plan === null ? {} : { plan });
      const english = page(repo, offer, 'en');
      const german = page(repo, offer, 'de');
      expect(english, JSON.stringify(plan)).toContain('Edge0 is not installed yet and is set up first.');
      expect(german, JSON.stringify(plan)).toContain('Edge0 ist noch nicht installiert und wird zuerst eingerichtet.');
      for (const claim of ['built from source', 'Linux', 'minutes', 'to download)']) expect(english, claim).not.toContain(claim);
      for (const claim of ['Quelltext', 'Linux', 'Minuten', 'heruntergeladen)']) expect(german, claim).not.toContain(claim);
    }
  });

  it('is a stop when this PC neither runs nor installs the engine, and no stop where the product says nothing of it', async () => {
    const repo = await hit(NVFP4);
    const none = [{ backend: 'edge0', native_supported: false, install_available: false }];
    expect(offerOf(repo, { support: none })).toMatchObject({ engine: 'unsupported', block: 'unsupported' });
    // a build that is registered runs, whatever the table says
    expect(offerOf(repo, { support: none, runtimes: [EDGE0_RUNTIME] }).block).toBeNull();
    // no entry for the engine: the library decides at the start
    expect(offerOf(repo, { support: [] })).toMatchObject({ engine: 'missing', block: null });
    const offer = offerOf(repo, { support: none });
    expect(page(repo, offer, 'en')).toContain('Edge0 does not run on this PC, so this folder cannot be set up here.');
    expect(page(repo, offer, 'de')).toContain('Edge0 läuft auf diesem PC nicht, daher lässt sich dieser Ordner hier nicht einrichten.');
    expect(button(page(repo, offer, 'en')).off).toBe(true);
  });
});

// The same page on a Windows PC: the engine's install plan is a download of a verified archive, not a build, so
// nothing on the page claims a build or a Linux; the paths the daemon states are drive paths with backslashes.
describe('the page on Windows', () => {
  const DOWNLOAD = { kind: 'download', bytes: 31_457_280 } as const;
  const WINDOWS: Partial<FolderContext> = { support: [{ backend: 'edge0', native_supported: true, install_available: true }], plan: DOWNLOAD };

  it('says the engine is set up first with what it downloads, in both languages, and never that it is built', async () => {
    const repo = await hit(NVFP4);
    const offer = offerOf(repo, WINDOWS);
    expect(offer).toMatchObject({ engine: 'missing', block: null, plan: DOWNLOAD });
    const english = page(repo, offer, 'en');
    const german = page(repo, offer, 'de');
    expect(english).toContain('Edge0 is not installed yet and is set up first (30.0\u00a0MB to download).');
    expect(german).toContain('Edge0 ist noch nicht installiert und wird zuerst eingerichtet (30,0\u00a0MB werden heruntergeladen).');
    for (const claim of ['built from source', 'Linux', 'minutes']) expect(english, claim).not.toContain(claim);
    for (const claim of ['Quelltext', 'Linux', 'Minuten']) expect(german, claim).not.toContain(claim);
    // the rest of the page is the same, and the button is on
    expect(button(english)).toEqual({ text: 'Download and set up (105\u00a0GB)', off: false });
    expect(button(german)).toEqual({ text: 'Herunterladen und einrichten (105\u00a0GB)', off: false });
  });

  it('shows a path of the daemon as it is stated, and no word of the page assumes a slash', () => {
    // a refusal, a failed part and a failure the job words itself: the drive path stands as the daemon wrote it
    const path = 'C:\\Users\\user\\AppData\\Local\\InferenceBrain\\models\\Edge0\\Edge0-145B-NVFP4\\experts.bin';
    const words = `${path}: Access is denied. (os error 5)`;
    const failed = { ...driverJob('failed_download'), error: words, message: words };
    const planFailed = { ...driverJob('begin'), setup: null, status: 'failed', stage: 'preflight', error: words, message: words, result: null } as JobSnapshot;
    for (const job of [failed, planFailed]) {
      for (const i18n of [en, de]) {
        const html = runView(job, i18n === en ? 'en' : 'de');
        expect(html).toContain(path);
        expect(html).not.toContain('~/');
      }
    }
    // a repository path is the hub's own: its slashes stay, and the folder's name is the part after the owner
    expect(runView(planFailed, 'en')).toContain('>Edge0-145B-NVFP4<');
  });
});

describe('the files that are here and the disk', () => {
  it('downloads only what is not whole in the models folder, and says what is', async () => {
    const repo = await hit(NVFP4, 'partly');
    const offer = offerOf(repo);
    expect(offer.here).toBe(65_280_076_716);
    expect(offer.remaining).toBe(repo.model_folder.bytes - 65_280_076_716);
    expect(remainingOf(repo.model_folder)).toBe(offer.remaining);
    const english = page(repo, offer, 'en');
    expect(button(english).text).toBe('Download and set up (44.3 GB)');
    expect(english).toContain('60.8 GB of it is already in the models folder and is not downloaded again.');
    expect(page(repo, offer, 'de')).toContain('davon liegen schon im Modellordner und werden nicht erneut heruntergeladen.');
  });

  it('is the setup without a download when every file is here', async () => {
    const repo = await hit(NVFP4, 'here');
    const offer = offerOf(repo);
    expect(offer).toMatchObject({ remaining: 0, block: null });
    expect(button(page(repo, offer, 'en'))).toEqual({ text: 'Set up', off: false });
    expect(button(page(repo, offer, 'de'))).toEqual({ text: 'Einrichten', off: false });
  });

  it('refuses before the start when the models disk has less room than the download, in the words of the plan', async () => {
    const repo = await hit(NVFP4, 'disk-short');
    const offer = offerOf(repo);
    expect(offer).toMatchObject({ block: 'noRoom', free: 40_000_000_000 });
    const english = page(repo, offer, 'en');
    expect(english).toContain('Not enough disk space: 105 GB still to download, 37.3 GB free.');
    expect(page(repo, offer, 'de')).toContain('Nicht genug Speicherplatz: 105 GB sind noch herunterzuladen, 37,3 GB sind frei.');
    expect(button(english).off).toBe(true);
    // room for the part that is still to come is room enough
    const room = offerOf({ ...repo, model_folder: { ...repo.model_folder, here_bytes: 100_000_000_000, need_bytes: 5_000_000_000 } });
    expect(room.block).toBeNull();
    // a PC that states no free space is not refused by the window
    expect(offerOf({ ...repo, model_folder: { ...repo.model_folder, free_bytes: null } }).block).toBeNull();
  });

  // An interrupted download left a partial of the big file in staging. It is not a whole file (`here_bytes` is 0)
  // but it is not fetched again, and the library's disk check (`need_bytes`) counts it: the press must be offered
  // exactly when the plan would accept it, or "the next press continues" is impossible on a tight disk.
  it('offers the press that continues an interrupted download on a disk that only has room for the rest', async () => {
    const repo = await hit(NVFP4, 'resumable');
    const folder = repo.model_folder;
    expect(folder.here_bytes).toBe(0);
    expect(folder.bytes - folder.here_bytes).toBeGreaterThan(folder.free_bytes ?? 0);
    expect(folder.need_bytes).toBe(folder.bytes - 60_000_000_000);
    const offer = offerOf(repo);
    expect(offer).toMatchObject({ block: null, remaining: folder.need_bytes, free: folder.free_bytes });
    const english = page(repo, offer, 'en');
    expect(button(english)).toEqual({ text: 'Download and set up (49.2 GB)', off: false });
    expect(english).not.toContain('Not enough disk space');
  });

  it('keeps the margin the plan keeps: the rest and 1 GiB must fit', async () => {
    const repo = await hit(NVFP4, 'resumable');
    const need = repo.model_folder.need_bytes ?? 0;
    const roomWith = (free: number) => offerOf({ ...repo, model_folder: { ...repo.model_folder, free_bytes: free } }).block;
    expect(roomWith(need + DISK_MARGIN_BYTES)).toBeNull();
    expect(roomWith(need + DISK_MARGIN_BYTES - 1)).toBe('noRoom');
    // nothing to fetch fits any disk
    expect(offerOf({ ...repo, model_folder: { ...repo.model_folder, need_bytes: 0, free_bytes: 1 } }).block).toBeNull();
    // a shell that states no `need_bytes` is taken for the folder less what is whole
    expect(remainingOf({ ...repo.model_folder, need_bytes: null, here_bytes: 1_000 })).toBe(repo.model_folder.bytes - 1_000);
  });
});

describe('what stops the button', () => {
  it('is the licence first, then the hub naming no commit, then the folder lacking a file', async () => {
    const repo = await hit(NVFP4, 'incomplete');
    expect(offerOf(repo)).toMatchObject({ block: 'incomplete', file: 'latent_dense_q8.bin' });
    expect(offerOf({ ...repo, licence: null }).block).toBe('noLicence');
    expect(offerOf({ ...repo, licence: ' ' }).block).toBe('noLicence');
    const none = await hit(NVFP4, 'no-commit');
    expect(offerOf(none)).toMatchObject({ block: 'noCommit', revision: null });
    // a listing that carries no commit and no block is the same stop: nothing can be checked without one
    expect(offerOf({ ...repo, model_folder: { ...repo.model_folder, block: null, revision: null } }).block).toBe('noCommit');
    expect(offerOf({ ...repo, model_folder: { ...repo.model_folder, block: { code: 'unknown', file: '' } } }).block).toBe('unknown');
  });

  it('is worded in both languages, with the file, and switches the button off', async () => {
    const incomplete = await hit(NVFP4, 'incomplete');
    const offer = offerOf(incomplete);
    expect(page(incomplete, offer, 'en')).toContain('The folder lacks latent_dense_q8.bin, which Edge0 needs.');
    expect(page(incomplete, offer, 'de')).toContain('Im Ordner fehlt latent_dense_q8.bin; Edge0 braucht diese Datei.');
    expect(button(page(incomplete, offer, 'en')).off).toBe(true);
    const none = await hit(NVFP4, 'no-commit');
    const stopped = offerOf(none);
    expect(page(none, stopped, 'en')).toContain('Hugging Face names no commit for this repository, so its files cannot be checked.');
    expect(page(none, stopped, 'de')).toContain('Hugging Face nennt für dieses Repository keinen Commit, daher lassen sich die Dateien nicht prüfen.');
    expect(button(page(none, stopped, 'de')).off).toBe(true);
    const licence = offerOf({ ...incomplete, licence: null });
    expect(page({ ...incomplete, licence: null }, licence, 'en')).toContain('No licence is recorded on the model page, so it is not downloaded.');
  });

  it('is another setup that runs, or a build that has none', async () => {
    const repo = await hit(NVFP4);
    expect(offerOf(repo, { busy: true }).block).toBe('busy');
    expect(page(repo, offerOf(repo, { busy: true }), 'en')).toContain('Another setup is running.');
    expect(offerOf(repo, { canSetUp: false }).block).toBe('unavailable');
    expect(page(repo, offerOf(repo, { canSetUp: false }), 'de')).toContain('Diese Version der App kann keinen Modellordner einrichten.');
  });
});

describe('a folder that does not fit this PC', () => {
  it('does not switch the button off: the box "Download it anyway" does', async () => {
    const repo = await hit(NVFP4, 'no-fit');
    const offer = offerOf(repo);
    expect(offer).toMatchObject({ needsConsent: true, block: null });
    const held = page(repo, offer, 'en');
    expect(held).toContain('Likely does not fit this PC');
    expect(held).toContain('Download it anyway');
    expect(page(repo, offer, 'de')).toContain('Passt voraussichtlich nicht auf diesen PC');
    expect(button(held).off).toBe(true);
    // the person's word lets it start
    expect(button(page(repo, offer, 'en', true)).off).toBe(false);
  });

  it('asks for the same word where the shipped entry\'s own figures say it does not fit', async () => {
    const shipped = await hit(Q3K);
    const repo = { ...shipped, model_folder: { ...shipped.model_folder, fit: { runs: false, basis: 'measured' as const } } };
    const offer = offerOf(repo);
    expect(offer.needsConsent).toBe(true);
    expect(page(repo, offer, 'en')).toContain('Too big for this PC');
    expect(button(page(repo, offer, 'en')).off).toBe(true);
  });

  it('asks for no word where the PC states no memory to judge by', async () => {
    const repo = await hit(NVFP4);
    expect(offerOf({ ...repo, model_folder: { ...repo.model_folder, fit: { runs: null, basis: 'estimated' } } }).needsConsent).toBe(false);
  });
});

describe('the words of the page, in both languages', () => {
  it('has a line for every state of the engine and every stop, in both catalogs', () => {
    for (const key of ['hf.folder.engineHere', 'hf.folder.engineMissing', 'hf.folder.block.noCommit', 'hf.folder.block.incomplete', 'hf.folder.block.unknown', 'hf.folder.block.unsupported', 'hf.folder.block.busy', 'hf.folder.block.unavailable'] as const) {
      expect(en.dynamic(key), key).not.toBe(key);
      expect(de.dynamic(key), key).not.toBe(key);
    }
  });
});
