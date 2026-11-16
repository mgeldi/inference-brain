// A model folder of the Hugging Face tab as data: what stands between the person and the one button
// that downloads and sets up the folder (`setup_model_folder`), and how the setup that button starts
// ended. Pure and without words: `words.ts` and the catalogs say each of these. Nothing here decides
// what the library decides. The licence rule, the commit rule, the completeness rule, the disk check and
// every refusal of the plan are the library's and are made again when the setup starts; the window
// only says them first, and does not offer a setup it knows will be refused.
import type { JobSnapshot, RuntimeRegistration } from '../../api';
import type { ModelFolder, RepoHit } from '../../api/huggingface';
import type { MessageKey } from '../../i18n';
import { folderSetupOf } from '../../app/setupUnderway';
import { folderVerdictOf, isRunning } from './model';

/** Where the engine of a folder stands on this PC: installed, set up first by the chain, or not offered here. */
export type FolderEngine = 'installed' | 'missing' | 'unsupported';

/** What stops the setup of a folder before it starts; `null` when nothing does. */
export type FolderBlock =
  | 'noLicence'
  | 'noCommit'
  | 'incomplete'
  /** The library states a stop this build has no word for. */
  | 'unknown'
  | 'unsupported'
  | 'noRoom'
  /** Another setup is under way: only one chain runs at a time. */
  | 'busy'
  /** This build of the app has no setup of a folder. */
  | 'unavailable';

export const FOLDER_BLOCK_KEY: Readonly<Record<FolderBlock, MessageKey>> = {
  noLicence: 'hf.block.noLicence',
  noCommit: 'hf.folder.block.noCommit',
  incomplete: 'hf.folder.block.incomplete',
  unknown: 'hf.folder.block.unknown',
  unsupported: 'hf.folder.block.unsupported',
  noRoom: 'hf.folder.refused.noRoom',
  busy: 'hf.folder.block.busy',
  unavailable: 'hf.folder.block.unavailable',
};

/**
 * How the engine that is not installed gets onto this PC, as its install plan says (`find_install_plan`, which
 * installs nothing): compiled here from pinned source (`build`: on Linux, minutes), a verified download
 * (`download`: on Windows, with its size where the release states one), a Python environment, or not known
 * (`unknown`: the plan could not be read). `finding` is the moment before the plan is read.
 */
export type EnginePlan = { readonly kind: 'finding' } | { readonly kind: 'build' | 'download' | 'python' | 'unknown'; readonly bytes: number | null };

/** What of this PC the offer of a folder reads. */
export interface FolderContext {
  readonly runtimes: readonly RuntimeRegistration[];
  /** The product's table of what each engine does on this system (`support` of the snapshot). */
  readonly support: readonly { readonly backend: string; readonly native_supported: boolean; readonly install_available: boolean }[];
  /** Another setup (a driver job) is under way. */
  readonly busy: boolean;
  /** The window can ask the shell for the setup of a folder (`IbApi.pairs`). */
  readonly canSetUp: boolean;
  /** The install plan of the engine while it is not installed; `null` when it is installed or no plan was asked for. */
  readonly plan?: EnginePlan | null;
}

/** Everything the page of a folder says above its one button, and what the button asks. */
export interface FolderOffer {
  /** The commit the setup is asked for; `null` when the hub names none (the setup is not offered). */
  readonly revision: string | null;
  /** The first file the folder lacks, for `incomplete`. */
  readonly file: string;
  readonly engine: FolderEngine;
  /** The version of the engine that is installed. */
  readonly version: string | null;
  /** How the engine that is not installed gets here: the page says "built from source" only for a build. */
  readonly plan: EnginePlan | null;
  readonly block: FolderBlock | null;
  /** The bytes of the folder still to download, as the library counts them: less the files that are whole in the models folder and the partials already staged. */
  readonly remaining: number;
  /** The bytes already in the models folder. */
  readonly here: number;
  readonly free: number | null;
  /** The folder does not fit this PC by the verdict: the setup starts only on the person's word. */
  readonly needsConsent: boolean;
}

/** Where the engine of `folder` stands: installed, set up first (this system has a recipe or runs it as it is), or not offered here. */
export function engineOf(folder: ModelFolder, context: Pick<FolderContext, 'runtimes' | 'support'>): { readonly state: FolderEngine; readonly version: string | null } {
  const installed = context.runtimes.find((runtime) => runtime.backend === folder.engine);
  if (installed !== undefined) return { state: 'installed', version: installed.version === '' ? null : installed.version };
  const entry = context.support.find((candidate) => candidate.backend === folder.engine);
  // A product that says nothing of the engine is not taken to refuse it: the library refuses at the start.
  const offered = entry === undefined || entry.native_supported || entry.install_available;
  return { state: offered ? 'missing' : 'unsupported', version: null };
}

/**
 * The margin a download leaves free beside what it still has to fetch: the library's `SPACE_MARGIN_BYTES`
 * (1 GiB), which the plan adds in its own disk check (`folder_plan::room_for`).
 */
export const DISK_MARGIN_BYTES = 1024 ** 3;

/**
 * The bytes the setup still downloads, as the library counts them (`need_bytes`: the folder less the files that
 * are whole and less the partials an interrupted download left staged, which are continued, not fetched again).
 * A shell that states none is taken for the folder less what is whole.
 */
export function remainingOf(folder: ModelFolder): number {
  return folder.need_bytes ?? Math.max(0, folder.bytes - folder.here_bytes);
}

/** The library's own disk check: what is still to come and the margin a download leaves do not fit in `free`. */
export function lacksRoom(need: number, free: number | null): boolean {
  return free !== null && need > 0 && need + DISK_MARGIN_BYTES > free;
}

/** What the folder page says and offers, in the order of the reasons the design names. */
export function folderOfferOf(repo: RepoHit, folder: ModelFolder, context: FolderContext): FolderOffer {
  const engine = engineOf(folder, context);
  const remaining = remainingOf(folder);
  const free = folder.free_bytes;
  const { block } = folder;
  const blocked = ((): FolderBlock | null => {
    if (repo.licence === null || repo.licence.trim() === '') return 'noLicence';
    if (block?.code === 'no_commit') return 'noCommit';
    if (block?.code === 'incomplete') return 'incomplete';
    if (block !== null) return 'unknown';
    // The listing names the commit the setup asks for: without one nothing can be checked.
    if (folder.revision === null || folder.revision === '') return 'noCommit';
    if (engine.state === 'unsupported') return 'unsupported';
    if (lacksRoom(remaining, free)) return 'noRoom';
    if (context.busy) return 'busy';
    return context.canSetUp ? null : 'unavailable';
  })();
  return {
    revision: folder.revision,
    file: block?.file ?? '',
    engine: engine.state,
    version: engine.version,
    plan: engine.state === 'missing' ? (context.plan ?? null) : null,
    block: blocked,
    remaining,
    here: folder.here_bytes,
    free,
    needsConsent: folderVerdictOf(folder).runs === false,
  };
}

// --- how the setup ended ------------------------------------------------------------------------------------

/**
 * What the plan of the setup refused before the engine was touched, as the job's `result` states it
 * (`error_code`, with the file, the model name or the sizes the refusal is about): a commit that moved,
 * a folder the engine does not run, a file that cannot be checked, bytes that are not what the hub lists,
 * not enough room. Nothing was downloaded.
 */
export type FolderRefusal =
  | { readonly kind: 'revisionMoved' | 'noCommit' }
  | { readonly kind: 'incomplete' | 'unverifiable' | 'mismatch'; readonly file: string }
  | { readonly kind: 'modelUnknown'; readonly name: string }
  /** A name that cannot be written as a file here, or one that another file of the folder has in other letters. */
  | { readonly kind: 'unsafeName'; readonly name: string }
  /** A file whose path would be longer than Windows opens: `chars` of at most `limit`. */
  | { readonly kind: 'pathTooLong'; readonly chars: number; readonly limit: number }
  | { readonly kind: 'noRoom'; readonly need: number; readonly free: number };

const text = (result: object, key: string): string | null => {
  const value: unknown = Reflect.get(result, key);
  return typeof value === 'string' && value !== '' ? value : null;
};

const count = (result: object, key: string): number | null => {
  const value: unknown = Reflect.get(result, key);
  return typeof value === 'number' && Number.isFinite(value) ? value : null;
};

/**
 * The refusal a failed setup job ended with, `null` for any other end (a part of the chain failed, which its
 * rows say) and for a refusal whose figures the job does not carry (the job's own words stand then). The
 * code is the job's `error_code`; the block codes of the search answer (`no_commit`, `incomplete`) are read
 * as well, in case the job states them the same way.
 */
export function folderRefusalOf(job: JobSnapshot): FolderRefusal | null {
  if (job.status !== 'failed' || typeof job.result !== 'object' || job.result === null) return null;
  const { result } = job;
  const code = text(result, 'error_code');
  const file = text(result, 'file');
  switch (code) {
    case 'folder_revision_moved':
      return { kind: 'revisionMoved' };
    case 'no_commit':
    case 'folder_no_commit':
      return { kind: 'noCommit' };
    case 'incomplete':
    case 'folder_incomplete':
      return file === null ? null : { kind: 'incomplete', file };
    case 'file_unverifiable':
      return file === null ? null : { kind: 'unverifiable', file };
    case 'git_object_mismatch':
      return file === null ? null : { kind: 'mismatch', file };
    case 'folder_model_unknown': {
      const name = text(result, 'name');
      return name === null ? null : { kind: 'modelUnknown', name };
    }
    case 'unsafe_name': {
      const name = text(result, 'name');
      return name === null ? null : { kind: 'unsafeName', name };
    }
    case 'path_too_long': {
      const chars = count(result, 'chars');
      const limit = count(result, 'limit');
      return chars === null || limit === null ? null : { kind: 'pathTooLong', chars, limit };
    }
    case 'folder_no_room': {
      const need = count(result, 'need');
      const free = count(result, 'free');
      return need === null || free === null ? null : { kind: 'noRoom', need, free };
    }
    default:
      return null;
  }
}

export const FOLDER_REFUSAL_KEY: Readonly<Record<FolderRefusal['kind'], MessageKey>> = {
  revisionMoved: 'hf.folder.refused.revisionMoved',
  noCommit: 'hf.folder.block.noCommit',
  incomplete: 'hf.folder.block.incomplete',
  unverifiable: 'hf.folder.refused.unverifiable',
  mismatch: 'hf.folder.refused.mismatch',
  modelUnknown: 'hf.folder.refused.modelUnknown',
  unsafeName: 'hf.folder.refused.unsafeName',
  pathTooLong: 'hf.folder.refused.pathTooLong',
  noRoom: 'hf.folder.refused.noRoom',
};

// --- where a cancel stopped the setup -----------------------------------------------------------------------

/**
 * Where the setup stood when it was cancelled, which decides what its end says was deleted: `plan` (the shell
 * reads the folder's file list; nothing is fetched), `engine` (the engine is installed or built; no model file
 * is fetched yet), `download` (a file of the folder is in transfer, which a cancel deletes) and `model` (any
 * other moment of the model part, such as checking the files that are already there, or the start).
 */
export type CancelPhase = 'plan' | 'engine' | 'download' | 'model';

export function cancelPhaseOf(job: JobSnapshot): CancelPhase {
  const { setup } = job;
  if (setup === null) return 'plan';
  if (setup.model.state === 'waiting') return 'engine';
  return job.stage === 'downloading' ? 'download' : 'model';
}

export const CANCELLED_BODY_KEY: Readonly<Record<CancelPhase, MessageKey>> = {
  plan: 'hf.folder.cancelled.plan',
  engine: 'hf.folder.cancelled.engine',
  download: 'hf.folder.cancelled.body',
  model: 'hf.folder.cancelled.model',
};

/** The setup of a folder has added the row (and stopped after it, at the start): the model is there. */
export function folderAdded(job: JobSnapshot): boolean {
  return job.setup?.model_key != null;
}

// --- the setup of a folder that is under way ---------------------------------------------------------------

/**
 * The setup of a model folder that has not ended, found as the daemon lists it (`jobs` of the snapshot): by its
 * label, because its job has no progress while the plan step reads the hub (`setup` is `null` then), and a
 * setup that is only in its plan step is running all the same. `repo` narrows it to one repository.
 */
export function runningFolderSetup(jobs: readonly JobSnapshot[], repo?: string): JobSnapshot | null {
  const wanted = repo?.toLowerCase();
  return (
    jobs.find((job) => {
      if (!isRunning(job)) return false;
      const named = folderSetupOf(job.label);
      return named !== null && (wanted === undefined || named.repo.toLowerCase() === wanted);
    }) ?? null
  );
}
