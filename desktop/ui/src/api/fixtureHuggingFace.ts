// What the fixture does for the Hugging Face search and download: invented repositories in the wire
// shape of `huggingface.ts`, a search that answers from them after a moment, and a download that
// plays the library's stages (the bytes arrive, the checksum is read, the file is put in place) on
// timers, with the refusals the library makes before a byte moves. FIXTURE-ONLY: nothing here is in
// the production bundle. Every repository, file, digest and count is invented; no digest is the
// digest of anything.
//
// The fit is the library's rule worked out here for the fixture machine (`fit` of files.rs): the
// largest complete model that fits the largest card with 2 GiB kept free, and the sentence that
// says why, in the library's shape. The download refuses the way the library does: no licence, no
// checksum, a digest that is not the listing's, a gated repository without a token stored in this
// session, a name that is taken. One repository (`CORRUPT_REPO`) plays a file whose bytes do not
// match: it fails the check and says the file was deleted.
//
// Paces: the default is a download of about five seconds, so that a spec can see it and cancel it;
// `?hf=fast` makes it about a second, for the specs that only need it to end, and `?hf=hold` stops
// it for good at 43 % (until it is cancelled), for a shot of the middle of a download. A download that
// carries the row to add (`add`) ends by adding it, as the library does; `?hfadd=refused` is the
// catalog that moved while the bytes came down: the file is there, the row is not, and the result
// says why (`add_error`).
//
// A model folder (Edge0's) is listed with what its page needs before the button: the commit, the fit and
// whether it is measured, the bytes already here, the free disk space and what blocks the setup; the
// setup of the folder (`folderSetup`) hands the one-button setup's chain (`fixturePairSetup.ts`) the script
// it plays. `?hffolder=` scripts the folder: `ok` (the default), `no-commit`, `incomplete`, `disk-short`,
// `here` (every file is in the models folder), `partly`, `no-fit` (the estimate says it does not fit), and
// the ends of a setup that was pressed: `moved`, `unknown-model`, `unverifiable`, `mismatch`, `no-room`
// (the plan refuses, with nothing written), `fail-download` and `another-model` (the chain's own).
import {
  DownloadResultSchema,
  HF_TOKEN_CREDENTIAL,
  SearchHitsSchema,
  type DownloadResult,
  type HubFile,
  type RepoHit,
  type SearchHits,
} from './huggingface';
import { BYTES_PER_GIB } from '../lib/size';
import type { FolderSetupRequest } from './pairs';
import type { ChainSubject, FolderSetup, Pace } from './fixturePairSetup';
import type { DownloadAdd, JobSnapshot, Notice, ProductAction, ProductSnapshot } from './types';

const BYTES_PER_MIB = 1024 ** 2;
/** What the library keeps free for the cache and the engine when it chooses a quant (`FIT_HEADROOM_BYTES`). */
const HEADROOM_BYTES = 2 * BYTES_PER_GIB;

/** The repository whose download passes the transfer and fails the check. */
export const CORRUPT_REPO = 'acme-labs/Garnet-7B-GGUF';
/** The repository that is gated: its download needs a token stored first. */
export const GATED_REPO = 'northwind-ai/Cedar-14B-gated-GGUF';
/** The repository whose card records no licence. */
export const NO_LICENCE_REPO = 'northwind-ai/halo-e4b-it-GGUF';
/** The repository that is a released model folder with a shipped setup entry. */
export const EDGE0_FOLDER_REPO = 'Edge0/Edge0-145B-q3k';

const WHERE = '~/.local/share/inference-brain/models';
/** The models folder of the Windows PC, as the daemon states it: a drive path, backslashes. */
const WINDOWS_MODELS = 'C:\\Users\\user\\AppData\\Local\\InferenceBrain\\models';

// --- the invented hub -------------------------------------------------------------------------------

/** A digest-shaped string made from `seed`: 64 lowercase hex digits that stand for nothing. */
function digestOf(seed: string): string {
  let state = 2166136261;
  let digits = '';
  for (let round = 0; digits.length < 64; round += 1) {
    for (const character of `${seed}:${String(round)}`) {
      state = Math.imul(state ^ character.charCodeAt(0), 16777619) >>> 0;
    }
    digits += state.toString(16).padStart(8, '0');
  }
  return digits.slice(0, 64);
}

interface FileDraft {
  readonly name: string;
  readonly quant: string | null;
  readonly gib: number;
  readonly role?: HubFile['role'];
  /** `false`: the hub publishes no checksum for it. */
  readonly checksum?: boolean;
}

function fileOf(repo: string, draft: FileDraft): HubFile {
  return {
    path: draft.name,
    quant: draft.quant,
    role: draft.role ?? 'model',
    bytes: Math.round(draft.gib * BYTES_PER_GIB),
    sha256: draft.checksum === false ? null : digestOf(`${repo}/${draft.name}`),
    parts: [],
  };
}

interface RepoDraft {
  readonly repo: string;
  readonly downloads: number;
  readonly likes: number;
  readonly licence: string | null;
  readonly gated?: boolean;
  /** The architecture the hub read from the GGUF header; none stated when absent. */
  readonly architecture?: string;
  readonly files: readonly FileDraft[];
  /** The repository is one released model folder (Edge0's): no file is listed, no quant is chosen. */
  readonly folder?: FolderDraft;
}

/** A released model folder, as `model_folder` of the search answers it. */
interface FolderDraft {
  readonly engine: string;
  readonly files: number;
  readonly bytes: number;
  /** The folder's files include the picture reader (`mmproj-BF16.gguf`, 907,543,008 bytes). */
  readonly vision?: boolean;
  /** The shipped setup entry that sets up this very repository, where there is one. */
  readonly setup?: { readonly pair: string; readonly label: string; readonly floor: { readonly ramMib: number; readonly memoryMib: number } };
}

/** How the folders of the fixture go: what the listing says, and how a setup that is pressed ends (`?hffolder=`). */
export const FOLDER_MODES = ['ok', 'no-commit', 'incomplete', 'disk-short', 'here', 'partly', 'resumable', 'no-fit', 'moved', 'unknown-model', 'unverifiable', 'mismatch', 'path-too-long', 'unsafe-name', 'no-room', 'fail-download', 'another-model'] as const;
export type FolderMode = (typeof FOLDER_MODES)[number];

/** The free space of the models disk, and what is short of a folder in `disk-short`. */
const FREE_BYTES = 1_200_000_000_000;
const SHORT_BYTES = 40_000_000_000;
/** The bytes of a folder that are whole in the models folder already, in `partly`: the files its sibling folder shares. */
const PARTLY_BYTES = 65_280_076_716;
/** The bytes an interrupted download left staged in `resumable`: not whole files, so `here_bytes` is 0, but not to be fetched again; the disk has room for the rest and its margin only. */
const STAGED_BYTES = 60_000_000_000;
/** The margin the plan keeps free beside what it still has to download (`SPACE_MARGIN_BYTES`). */
const DISK_MARGIN_BYTES = 1024 ** 3;
/** The context the library's rule judges a folder at (edge0-infer's own default). */
const FOLDER_CONTEXT = 131_072;

/** The commit of a repository's listing: 40 hex digits that stand for nothing. */
function revisionOf(repo: string): string {
  return digestOf(`${repo}@commit`).slice(0, 40);
}

/** Smallest first, the way the library lists them. */
function filesOf(draft: RepoDraft): HubFile[] {
  return draft.files.map((file) => fileOf(draft.repo, file)).sort((a, b) => a.bytes - b.bytes);
}

const REPOS: readonly RepoDraft[] = [
  // A fixture for choosing one named release file out of several in the same repository.
  { repo: 'jesdga/Gemma-4-Basalt', downloads: 1, likes: 0, licence: 'apache-2.0', files: [
    { name: 'Gemma-4-12B-it-F8.basalt', quant: null, gib: 12 },
    { name: 'Gemma-4-26B-A4B-it-NVFP4-F8.basalt', quant: null, gib: 18 },
  ] },
  { repo: 'prithivMLmods/Domyn-Edge-SFT-GGUF', downloads: 1, likes: 0, licence: 'apache-2.0', files: [
    { name: 'Domyn-Edge-SFT.Q4_K_M.gguf', quant: 'Q4_K_M', gib: 2.3 },
  ] },
  {
    repo: 'acme-labs/Aster-35B-A3B-GGUF',
    downloads: 1_240_000,
    likes: 910,
    licence: 'apache-2.0',
    files: [
      { name: 'aster-35b-a3b.gguf', quant: 'Q4_K_XL', gib: 21.4 },
      { name: 'aster-35b-a3b-Q2_K.gguf', quant: 'Q2_K', gib: 12.8 },
      { name: 'aster-35b-a3b-Q5_K_M.gguf', quant: 'Q5_K_M', gib: 25.1 },
      { name: 'aster-35b-a3b-Q6_K.gguf', quant: 'Q6_K', gib: 31.2 },
      { name: 'aster-35b-a3b-Q8_0.gguf', quant: 'Q8_0', gib: 37.6 },
      { name: 'mmproj-aster-F16.gguf', quant: 'F16', gib: 1.2, role: 'projector' },
    ],
  },
  {
    repo: 'acme-labs/Iron-9B-GGUF',
    downloads: 148_000,
    likes: 96,
    licence: 'apache-2.0',
    files: [
      // The archived card `iron-9b` records this file and the hub's digest of it: "Download again"
      // of the model card archive asks for exactly this pair.
      { name: 'iron-9b.gguf', quant: 'Q4_K_M', gib: 12.8 },
    ],
  },
  {
    repo: 'acme-labs/borealis-27b-it-GGUF',
    downloads: 612_000,
    likes: 482,
    licence: 'mit',
    files: [
      { name: 'borealis-27b.gguf', quant: 'Q4_K_M', gib: 16.5 },
      { name: 'borealis-27b-Q3_K_M.gguf', quant: 'Q3_K_M', gib: 13.4 },
      { name: 'borealis-27b-Q8_0.gguf', quant: 'Q8_0', gib: 28.7 },
      { name: 'borealis-27b-imatrix.gguf', quant: null, gib: 0.2, role: 'importance_matrix' },
    ],
  },
  {
    repo: 'acme-labs/Cedar-14B-GGUF',
    downloads: 88_400,
    likes: 133,
    licence: 'acme-community',
    files: [
      { name: 'cedar-14b.gguf', quant: 'Q5_K_M', gib: 10.5 },
      { name: 'cedar-14b-Q4_K_M.gguf', quant: 'Q4_K_M', gib: 8.9 },
      { name: 'cedar-14b-BF16.gguf', quant: 'BF16', gib: 27.9 },
    ],
  },
  {
    repo: 'acme-labs/Dune-Scout-17B-16E-Instruct-GGUF',
    downloads: 41_200,
    likes: 77,
    licence: 'apache-2.0',
    files: [
      { name: 'dune-scout-17b-IQ2_S.gguf', quant: 'IQ2_S', gib: 40.2 },
      { name: 'dune-scout-17b.gguf', quant: 'Q4_K_M', gib: 65.4 },
    ],
  },
  {
    repo: CORRUPT_REPO,
    downloads: 9_640,
    likes: 18,
    licence: 'mit',
    files: [
      { name: 'garnet-7b-Q4_K_M.gguf', quant: 'Q4_K_M', gib: 4.4 },
      { name: 'garnet-7b-Q8_0.gguf', quant: 'Q8_0', gib: 7.7, checksum: false },
      { name: 'garnet-7b-F16.gguf', quant: 'F16', gib: 14.5 },
    ],
  },
  {
    repo: GATED_REPO,
    downloads: 205_000,
    likes: 340,
    licence: 'cedar-community',
    gated: true,
    files: [
      { name: 'cedar-14b-gated-Q4_K_M.gguf', quant: 'Q4_K_M', gib: 8.9 },
      { name: 'cedar-14b-gated-Q8_0.gguf', quant: 'Q8_0', gib: 14.9 },
    ],
  },
  {
    repo: NO_LICENCE_REPO,
    downloads: 1_320,
    likes: 4,
    licence: null,
    files: [{ name: 'halo-e4b.gguf', quant: 'Q8_0', gib: 4.1 }],
  },
  // The released Edge0 folders (the sizes and counts of the real ones): the hub lists the engine's
  // whole folder, two GGUF files among its files, and the library lists none of them. Every folder holds
  // the same picture reader (`mmproj-BF16.gguf`), so each carries `vision`. Only the Q3_K 145B has a
  // shipped setup entry; its floor is the candidate's (`pairs/candidates.toml`).
  {
    repo: EDGE0_FOLDER_REPO,
    downloads: 6_480,
    likes: 41,
    licence: 'other: edge0-community-model-1.0',
    files: [],
    folder: {
      engine: 'edge0',
      files: 68,
      bytes: 105_367_159_157,
      vision: true,
      setup: { pair: 'edge0-145b-q3k', label: 'Edge0 145B Q3_K', floor: { ramMib: 51_200, memoryMib: 67_584 } },
    },
  },
  { repo: 'Edge0/Edge0-145B-NVFP4', downloads: 3_120, likes: 22, licence: 'other: edge0-community-model-1.0', files: [], folder: { engine: 'edge0', files: 20, bytes: 112_854_040_924, vision: true } },
  { repo: 'Edge0/Edge0-120B-q3k', downloads: 2_210, likes: 15, licence: 'other: edge0-community-model-1.0', files: [], folder: { engine: 'edge0', files: 68, bytes: 92_280_832_368, vision: true } },
  { repo: 'Edge0/Edge0-120B-NVFP4', downloads: 1_870, likes: 12, licence: 'other: edge0-community-model-1.0', files: [], folder: { engine: 'edge0', files: 20, bytes: 97_628_717_400, vision: true } },
  // A repository of the same maker that is an ordinary GGUF one, whose file names no quant: the
  // result's quant is the file's own long name, which must not push the verdict out of its line.
  {
    repo: 'Edge0/Edge0-35B-A3B-preview-GGUF',
    downloads: 960,
    likes: 8,
    licence: 'other: edge0-community-model-1.0',
    files: [{ name: 'Edge0-35B-A3B-preview-lossless.gguf', quant: null, gib: 18.2 }],
  },
];

// --- what the library would say about this machine --------------------------------------------------

interface Budget {
  readonly gpu: string | null;
  readonly bytes: number;
}

/** The largest card, else the system memory (`budget_of`). `null` when the machine states neither. */
function budgetOf(product: ProductSnapshot): Budget | null {
  const cards = product.hardware.gpu.flatMap((card) => (card.memory_mib === null ? [] : [{ gpu: card.name, bytes: card.memory_mib * BYTES_PER_MIB }]));
  const biggest = cards.sort((a, b) => b.bytes - a.bytes)[0];
  if (biggest !== undefined) return biggest;
  const memory = product.hardware.memory_bytes;
  return memory === null ? null : { gpu: null, bytes: memory };
}

/** `human::bytes` of the library, so that the reason reads as it would from the real thing. */
function humanBytes(count: number): string {
  const units = ['B', 'KiB', 'MiB', 'GiB'];
  let value = count;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value.toFixed(1)} ${units[unit] ?? 'B'}`;
}

function labelOf(file: HubFile): string {
  return `${file.quant ?? file.path} (${humanBytes(file.bytes)})`;
}

/** `fit` of files.rs for `files`: the largest complete model under the budget less the headroom, and the sentence. */
function fitOf(repo: string, files: readonly HubFile[], budget: Budget): RepoHit['fit'] {
  const models = files.filter((file) => file.role === 'model');
  const usable = Math.max(0, budget.bytes - HEADROOM_BYTES);
  const aside = files.length - models.length;
  const asideWords = aside === 0 ? '' : ` (${String(aside)} listed file(s) are shards, projectors or importance matrices, which are no complete model on their own and were not considered)`;
  const budgetWords = `${humanBytes(budget.bytes)} on ${budget.gpu ?? 'the system memory'} (${humanBytes(usable)} of it, compared by file size, with ${humanBytes(HEADROOM_BYTES)} kept free for the key/value cache and the engine)`;
  const capacity = { budget, reserve_bytes: HEADROOM_BYTES };
  if (models.length === 0) return { ...capacity, chosen: null, reason: `\`${repo}\` has no complete GGUF model to choose from${asideWords}.` };
  const fitting = models.filter((file) => file.bytes <= usable).sort((a, b) => b.bytes - a.bytes)[0];
  if (fitting === undefined) {
    const smallest = [...models].sort((a, b) => a.bytes - b.bytes)[0];
    const over = smallest === undefined ? 0 : Math.max(0, smallest.bytes - usable);
    return {
      ...capacity,
      chosen: null,
      reason: `nothing of \`${repo}\` fits ${budgetWords}: the smallest is ${smallest === undefined ? '' : labelOf(smallest)}, which is ${humanBytes(over)} more than the free part${asideWords}.`,
    };
  }
  const larger = models.filter((file) => file.bytes > fitting.bytes).length;
  const largerWords = larger === 0 ? 'none is larger' : larger === 1 ? '1 of them is larger' : `${String(larger)} of them are larger`;
  return {
    ...capacity,
    chosen: fitting,
    reason: `${labelOf(fitting)} is the largest of the ${String(models.length)} quantisations of \`${repo}\` that fits ${budgetWords}; ${largerWords}${asideWords}.`,
  };
}

/**
 * What the shipped setup entry's own figures say of this PC (`pairs/folder_setup.rs`): the entry's
 * floor, system memory and system memory with the card, which the library's judge also reads.
 * `null` where the PC states no card or no system memory.
 */
function runsOn(product: ProductSnapshot, floor: { readonly ramMib: number; readonly memoryMib: number }): boolean | null {
  const card = product.hardware.gpu.reduce((most, gpu) => Math.max(most, gpu.memory_mib ?? 0), 0);
  const ram = (product.hardware.memory_bytes ?? 0) / BYTES_PER_MIB;
  if (card === 0 || ram === 0) return null;
  return ram >= floor.ramMib && card + ram >= floor.memoryMib;
}

/**
 * The verdict of a folder (`fit` of `ModelFolder`): the shipped entry's own figures, `measured`; any other
 * folder gets the rule of the memory check worked out from the listing's sizes, `estimated`, with the same
 * floors scaled to its size (the shipped entry's own: 51 % of the folder in system memory, 67 % with the card).
 */
function folderFitOf(draft: FolderDraft, product: ProductSnapshot, mode: FolderMode): { readonly runs: boolean | null; readonly basis: 'measured' | 'estimated' } {
  if (draft.setup !== undefined) return { runs: runsOn(product, draft.setup.floor), basis: 'measured' };
  if (mode === 'no-fit') return { runs: false, basis: 'estimated' };
  const mib = draft.bytes / BYTES_PER_MIB;
  return { runs: runsOn(product, { ramMib: mib * 0.51, memoryMib: mib * 0.67 }), basis: 'estimated' };
}

function folderOf(draft: RepoDraft, product: ProductSnapshot, mode: FolderMode): RepoHit['model_folder'] {
  const { folder } = draft;
  if (folder === undefined) return null;
  const { setup } = folder;
  const noCommit = mode === 'no-commit';
  const here = mode === 'here' ? folder.bytes : mode === 'partly' ? PARTLY_BYTES : 0;
  const need = Math.max(0, folder.bytes - here - (mode === 'resumable' ? STAGED_BYTES : 0));
  return {
    engine: folder.engine,
    files: folder.files,
    bytes: folder.bytes,
    setup: setup === undefined ? null : { pair: setup.pair, label: setup.label, runs: runsOn(product, setup.floor) },
    revision: noCommit ? null : revisionOf(draft.repo),
    fit: folderFitOf(folder, product, mode),
    here_bytes: here,
    need_bytes: need,
    free_bytes: mode === 'disk-short' ? SHORT_BYTES : mode === 'resumable' ? need + DISK_MARGIN_BYTES : FREE_BYTES,
    block: noCommit ? { code: 'no_commit', file: '' } : mode === 'incomplete' ? { code: 'incomplete', file: 'latent_dense_q8.bin' } : null,
    vision: folder.vision === true,
  };
}

/** The listing of every repository for this machine. */
function listing(product: ProductSnapshot, mode: FolderMode = 'ok'): RepoHit[] {
  const budget = budgetOf(product);
  return REPOS.map((draft) => {
    const files = filesOf(draft);
    return {
      repo: draft.repo,
      downloads: draft.downloads,
      likes: draft.likes,
      gated: draft.gated ?? false,
      licence: draft.licence,
      files,
      fit: budget === null || draft.folder !== undefined ? null : fitOf(draft.repo, files, budget),
      model_folder: folderOf(draft, product, mode),
      note: null,
      task: null,
      architecture: draft.architecture ?? null,
    };
  });
}

/** The repositories whose name has every word of `query`, in the hub's order (most downloaded first). */
export function searchHits(product: ProductSnapshot, query: string, mode: FolderMode = 'ok'): SearchHits {
  const words = query.toLowerCase().split(/\s+/).filter((word) => word !== '');
  const repos = listing(product, mode)
    .filter((repo) => words.every((word) => repo.repo.toLowerCase().includes(word)))
    .sort((a, b) => b.downloads - a.downloads);
  return SearchHitsSchema.parse({ query: query.trim(), repos, token_credential: HF_TOKEN_CREDENTIAL, token_note: null });
}

// --- the jobs ---------------------------------------------------------------------------------------

/** What the fixture lends the actions below. */
export interface HubHost {
  product(): ProductSnapshot;
  newJob(label: string, status: JobSnapshot['status'], outcome?: { result?: unknown; error?: string }): JobSnapshot;
  patchJob(id: string, patch: Partial<JobSnapshot>): void;
  jobStatus(id: string): JobSnapshot['status'] | null;
  later(milliseconds: number, work: () => void): void;
  /** The scripted refusal of the next mutation, once; `null` when there is none. A rejection throws. */
  refusal(): string | null;
  /** The catalog gets the row of a download that carries one, as the library writes it (`register.rs`). */
  addModel(add: DownloadAdd, repo: string, path: string): { readonly key: string; readonly name: string };
  /**
   * The file arrived: the archived card whose recorded source names this repository and file has its
   * artifact on this PC again, which is all `UnarchiveModel` asks of it (`archiving.rs`).
   */
  markDownloaded(repo: string, file: string, bytes: number): void;
  /** What the shell's core says to the window when a job ends a way a person should hear of (`events.rs`). */
  tell(notice: Notice): void;
}

interface HubPace {
  readonly search: number;
  readonly tick: number;
  readonly check: number;
  readonly place: number;
  /** The tick after which the bytes stop coming, for good; `null` lets the download end. */
  readonly holdAt: number | null;
}

const SLOW: HubPace = { search: 500, tick: 150, check: 1100, place: 500, holdAt: null };
const FAST: HubPace = { search: 120, tick: 20, check: 120, place: 60, holdAt: null };
const HOLD: HubPace = { ...FAST, holdAt: 16 };
/** `?hf=plan`: the plan step of a folder's setup (the shell reads the file list) does not end within a test's time. */
const PLAN: HubPace = { ...FAST };
/** Steps of a download: the percent it moves each tick is a fortieth of the file. */
const TICKS = 40;

/** What a download is about to put in place: the file, its licence and the row it was asked to add. */
interface Landing {
  readonly repo: string;
  readonly file: HubFile;
  readonly licence: string;
  readonly add: DownloadAdd | null;
}

/** The words a download ends with, by what became of the row it was asked to add. */
function downloadEnd(said: string, added: { readonly key: string } | null, addError: string | null): string {
  if (addError !== null) return `${said}; the file is in the models folder, and it could not be added to your models: ${addError}`;
  return added === null ? `${said}; no model was registered` : `${said}; added to your models as \`${added.key}\``;
}

function failedJob(host: HubHost, label: string, error: string, stage: JobSnapshot['stage'] = 'queued'): string {
  const job = host.newJob(label, 'running');
  host.patchJob(job.id, { status: 'failed', stage, error, message: error });
  return job.id;
}

/** What the library says when the catalog moved while the file came down (`CatalogMoved`). */
const ADD_REFUSED = 'the daemon runs ~/.config/inference-brain/other.models.toml now, and this window was showing ~/.config/inference-brain/inference-brain.models.toml: the window shows the new catalog now. Check it, and make the change again.';

/** The pace of a folder's chain, from the pace of the hub: `?hf=fast` is a moment, `?hf=hold` stops the download at its half for good, `?hf=plan` stays in the plan step. */
function folderPace(pace: HubPace): Pace {
  if (pace === SLOW) return { plan: 1200, engine: 500, model: 500, start: 500, verify: 1500, holdAt: null };
  if (pace === PLAN) return { plan: 60_000, engine: 30, model: 30, start: 30, verify: 60, holdAt: null };
  return { plan: 40, engine: 30, model: 30, start: 30, verify: 60, holdAt: pace.holdAt === null ? null : 4 };
}

/** What the plan step of the setup refuses in `mode`, in the library's words and with the figures of its `result`. */
function planRefusal(mode: FolderMode, folder: NonNullable<RepoHit['model_folder']>, request: FolderSetupRequest, remaining: number): { readonly words: string; readonly result: Readonly<Record<string, unknown>> } | null {
  const refuse = (error_code: string, words: string, more: Readonly<Record<string, unknown>> = {}) => ({ words, result: { ok: false, error: words, error_code, ...more } });
  if (request.revision !== folder.revision) return refuse('folder_revision_moved', 'the repository changed on Hugging Face since it was listed: search again');
  switch (mode) {
    case 'moved':
      return refuse('folder_revision_moved', 'the repository changed on Hugging Face since it was listed: search again');
    case 'unknown-model':
      return refuse('folder_model_unknown', 'Edge0 as this app sets it up does not run the model `edge0-999b-fp4`: nothing was downloaded', { name: 'edge0-999b-fp4' });
    case 'unverifiable':
      return refuse('file_unverifiable', '`tokenizer.model` has no SHA-256 on the hub and is not a small file of the folder: nothing was downloaded', { file: 'tokenizer.model' });
    case 'mismatch':
      return refuse('git_object_mismatch', '`model.json` did not arrive as the hub lists it: nothing was written', { file: 'model.json' });
    case 'path-too-long':
      return refuse('path_too_long', 'a model file would be 281 characters, and Windows opens a path of at most 259 of them: nothing was downloaded; put the models folder higher in the filesystem, and start the download again', { chars: 281, limit: 259 });
    case 'unsafe-name':
      return refuse('unsafe_name', '`Index.TXT` is not a name this client writes a path from: another file of the folder has the same name in other letters', { name: 'Index.TXT' });
    case 'no-room':
      return refuse('folder_no_room', `not enough disk space: ${humanBytes(remaining)} still to download, ${humanBytes(SHORT_BYTES)} free`, { need: remaining, free: SHORT_BYTES });
    default:
      return null;
  }
}

export class HubFixture {
  private tokenSaved = false;
  private readonly pace: HubPace;
  private readonly addRefused: boolean;
  /** `?hfvision=on|off|failed`: what became of the picture reader beside the row the download adds. */
  private readonly vision: 'on' | 'off' | 'failed' | null;
  /** `?hffolder=`: how the model folders go (`FOLDER_MODES`). */
  private readonly folderMode: FolderMode;

  constructor(search: string = typeof location === 'undefined' ? '' : location.search) {
    const query = new URLSearchParams(search);
    const pace = query.get('hf');
    this.pace = pace === 'fast' ? FAST : pace === 'hold' ? HOLD : pace === 'plan' ? PLAN : SLOW;
    this.addRefused = query.get('hfadd') === 'refused';
    const vision = query.get('hfvision');
    this.vision = vision === 'on' || vision === 'off' || vision === 'failed' ? vision : null;
    const folder = query.get('hffolder');
    this.folderMode = FOLDER_MODES.find((mode) => mode === folder) ?? 'ok';
  }

  /** Plays the two actions of the hub, and notes a token stored for it; `null` for any other action. */
  play(host: HubHost, action: ProductAction): string | null {
    if (action.action === 'store_credential' && action.name === HF_TOKEN_CREDENTIAL) this.tokenSaved = true;
    if (action.action === 'search_models') return this.search(host, action.query);
    if (action.action === 'download_model') return this.download(host, action);
    return null;
  }

  private search(host: HubHost, query: string): string {
    const label = `Search Hugging Face for ${query}`;
    const refused = host.refusal();
    if (refused !== null) return failedJob(host, label, refused);
    if (query.trim() === '') return failedJob(host, label, 'a search needs a word to search for');
    const job = host.newJob(label, 'running');
    host.patchJob(job.id, { stage: 'preflight', message: `Searching Hugging Face for \`${query.trim()}\`` });
    host.later(this.pace.search, () => {
      if (host.jobStatus(job.id) !== 'running') return;
      const result = searchHits(host.product(), query, this.folderMode);
      host.patchJob(job.id, { status: 'succeeded', stage: 'complete', progress: 1, result, message: `Searched Hugging Face: ${String(result.repos.length)} repositories listed; nothing was downloaded` });
    });
    return job.id;
  }

  /**
   * The setup of a model folder (`setup_model_folder`): the subject the chain sets up and the script it plays,
   * or the words of the refusal the command itself gives (a repository that is no folder). What the plan
   * step refuses is part of the script: it ends the job before any part of the chain has begun.
   */
  folderSetup(product: ProductSnapshot, request: FolderSetupRequest): FolderSetup {
    const found = listing(product, this.folderMode).find((candidate) => candidate.repo === request.repo);
    const folder = found?.model_folder ?? null;
    if (found === undefined || folder === null) return `repository \`${request.repo}\` is not a model folder on the hub`;
    const remaining = folder.need_bytes ?? Math.max(0, folder.bytes - folder.here_bytes);
    const name = found.repo.split('/').slice(1).join('/');
    const subject: ChainSubject = {
      id: folder.setup?.pair ?? name.toLowerCase(),
      label: folder.setup?.label ?? name,
      backend: folder.engine,
      repo: found.repo,
      file: '',
      size_bytes: remaining,
    };
    const pace = folderPace(this.pace);
    const mode = this.folderMode === 'fail-download' || this.folderMode === 'another-model' ? this.folderMode : 'ok';
    // Linux builds the engine on this PC and keeps its models under the home folder; Windows downloads it and uses a drive path.
    const windows = product.hardware.os === 'windows';
    const artifact = windows ? `${WINDOWS_MODELS}\\${found.repo.replaceAll('/', '\\')}` : `${WHERE}/${found.repo}`;
    return { subject, script: { refusal: planRefusal(this.folderMode, folder, request, remaining), build: !windows, artifact, ...(windows ? { failWords: `${artifact}\\experts.bin: Access is denied. (os error 5)` } : {}), pace, mode, context: FOLDER_CONTEXT } };
  }

  /** What the library refuses before a byte is asked for, in its words; `null` when the download may start. */
  private refusal(host: HubHost, repo: string, file: string, digest: string): { file: HubFile; licence: string } | string {
    const found = listing(host.product()).find((candidate) => candidate.repo === repo);
    if (found === undefined) return `repository \`${repo}\` is not on the hub (or is not readable without a token)`;
    const chosen = found.files.find((candidate) => candidate.path === file);
    if (chosen === undefined) return `\`${file}\` is not a file of repository \`${repo}\``;
    if (found.licence === null) {
      return `repository \`${repo}\` records no licence on its card, so this program will not download it; ask the author to state one, and choose a model whose licence is recorded`;
    }
    if (chosen.sha256 === null) return `the hub publishes no SHA-256 for \`${file}\` of \`${repo}\`, so its bytes cannot be verified and it is not downloaded`;
    if (chosen.sha256 !== digest) {
      return `\`${file}\` of \`${repo}\` is published by the hub as SHA-256 ${chosen.sha256}, and the caller named ${digest}: nothing was downloaded`;
    }
    if (found.gated && !this.tokenSaved) {
      return `repository \`${repo}\` is gated: it is only served to an account that was given access, and this program has no Hugging Face token to ask with. Store the credential \`${HF_TOKEN_CREDENTIAL}\` (Settings, Credentials) and start the download again.`;
    }
    const path = `${WHERE}/${repo}/${file}`;
    if (host.product().catalog.models.some((model) => model.artifact === path)) {
      return `the model file ${path} already exists; nothing was downloaded and nothing was overwritten`;
    }
    return { file: chosen, licence: found.licence };
  }

  private download(host: HubHost, action: Extract<ProductAction, { action: 'download_model' }>): string {
    const { repo, file, expected_sha256: digest } = action;
    const label = `Download ${file} of ${repo}`;
    const scripted = host.refusal();
    if (scripted !== null) return failedJob(host, label, scripted);
    const checked = this.refusal(host, repo, file, digest);
    if (typeof checked === 'string') return failedJob(host, label, checked);
    const job = host.newJob(label, 'running');
    this.transfer(host, job.id, { repo, file: checked.file, licence: checked.licence, add: action.add ?? null });
    return job.id;
  }

  /** The bytes arrive, the file is checked, the file is put in place: the library's three stages. */
  private transfer(host: HubHost, id: string, target: Landing): void {
    const { repo, file } = target;
    const total = file.bytes;
    const alive = (): boolean => host.jobStatus(id) === 'running';
    const step = (index: number): void => {
      if (!alive()) return;
      const done = Math.min(total, Math.round((total / TICKS) * index));
      host.patchJob(id, { stage: 'downloading', downloaded_bytes: done, total_bytes: total, progress: done / total, message: `Downloaded ${humanBytes(done)}` });
      if (index === this.pace.holdAt) return;
      if (index < TICKS) host.later(this.pace.tick, () => { step(index + 1); });
      else this.check(host, id, target);
    };
    host.patchJob(id, { stage: 'downloading', total_bytes: total, progress: 0, message: `Downloading ${file.path} of ${repo}` });
    host.later(this.pace.tick, () => { step(1); });
  }

  private check(host: HubHost, id: string, target: Landing): void {
    const { repo, file, licence, add } = target;
    host.patchJob(id, { stage: 'verifying', message: 'Checking the SHA-256 the hub published' });
    host.later(this.pace.check, () => {
      if (host.jobStatus(id) !== 'running') return;
      if (repo === CORRUPT_REPO) {
        const actual = digestOf(`${file.path}:damaged`);
        const error = `\`${file.path}\` arrived as SHA-256 ${actual} and the hub published ${file.sha256 ?? ''}: the file was deleted and nothing was written to the models folder`;
        host.patchJob(id, { status: 'failed', stage: 'verifying', error, message: error });
        return;
      }
      host.patchJob(id, { stage: 'publishing', message: 'Writing the file to the models folder' });
      host.later(this.pace.place, () => {
        if (host.jobStatus(id) !== 'running') return;
        const path = `${WHERE}/${repo}/${file.path}`;
        const said = `${file.path} of ${repo}: ${humanBytes(file.bytes)} written to the models folder and verified against the SHA-256 the hub publishes (licence ${licence})`;
        // The library writes the row as the last step of the job, when the download carried one.
        const refused = add !== null && this.addRefused;
        const added = add === null || refused ? null : host.addModel(add, repo, path);
        // The bytes are in the models folder: the archived card whose source names them can come back.
        host.markDownloaded(repo, file.path, file.bytes);
        const addError = refused ? ADD_REFUSED : null;
        const vision = added === null ? null : this.vision;
        const visionError = vision === 'failed' ? 'the picture reader mmproj-aster-F16.gguf failed its checksum' : null;
        const result: DownloadResult = DownloadResultSchema.parse({ repo, file: file.path, path, bytes: file.bytes, sha256: file.sha256, licence, added, add_error: addError, vision, vision_error: visionError });
        host.patchJob(id, {
          status: 'succeeded',
          stage: 'complete',
          progress: 1,
          result,
          message: downloadEnd(said, added, addError),
        });
        // The core tells a download that left a file and no row once, after the product event of its end.
        if (refused) host.tell({ kind: 'download_not_added', job: id, file: file.path.split('/').pop() ?? file.path });
      });
    });
  }
}
