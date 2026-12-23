// The Hugging Face search as data: which files of a repository a person can choose from, which is
// chosen for this PC, what stops a download before it starts, how a download job reads (its stage,
// its percent, how it ended) and the draft a verified file becomes. Pure and without words: the
// panel puts a catalog key to each of these, so a test can read every rule without drawing it.
//
// Nothing here decides what the library decides. The licence rule, the checksum rule, the gated
// rule and the size rules are the library's (`src/product/service/hf/`) and it enforces them again
// whatever the window does; the window only says them first, in words, and does not offer a
// download it knows will be refused.
import { releaseDefaults, releaseRuntimes, reviewedRelease } from './releaseModels';
import { basaltPackRelease } from './basaltPackRelease';
import strataInklingPins from '../../../../../assets/strata-inkling-models.txt?raw';
import freeTokenArchitectures from '../../../../../assets/freetoken-gguf-architectures.txt?raw';
import type { FolderFit, HubFile, ModelFolder, RepoHit, SearchHits } from '../../api/huggingface';
import type { DownloadAdd, JobSnapshot, ModelDraft, RuntimeRegistration } from '../../api';
import type { MessageKey } from '../../i18n';
import { DEFAULT_CONTEXT, draftOf, nameFrom, readsFormat, type FormatSupport } from '../models/addModel';
import { BYTES_PER_GIB } from '../../lib/size';

/** The last path component, lower case: how a suggestion's file name is compared with a listing. */
export function leaf(path: string): string {
  return (path.split(/[\\/]/).pop() ?? '').toLowerCase();
}

/** The files a download is for: complete models, not shards, projectors or importance matrices. */
export function modelFiles(repo: RepoHit): readonly HubFile[] {
  return repo.files.filter((file) => file.role === 'model');
}

/** Whether the repository lists a picture reader (a projector file): its model can read images. A
 *  released model folder lists no file; it says itself whether its files include the reader (`vision`). */
export function readsImages(repo: RepoHit): boolean {
  return repo.model_folder === null ? repo.files.some((file) => file.role === 'projector') : repo.model_folder.vision;
}

/** Whether the repository is one released model folder (Edge0's): nothing in it is a file to pick. */
export function isModelFolder(repo: RepoHit): repo is RepoHit & { readonly model_folder: ModelFolder } {
  return repo.model_folder !== null;
}

/** How many listed files are not a complete model (shown as one line, so that a person knows); the
 *  parts of a split model are the model's, not set aside. */
export function setAside(repo: RepoHit): number {
  return repo.files.length - modelFiles(repo).length;
}

/** The repository `id` of a search, however its case was typed. */
export function repoOf(hits: SearchHits, id: string): RepoHit | null {
  const wanted = id.toLowerCase();
  return hits.repos.find((repo) => repo.repo.toLowerCase() === wanted) ?? null;
}

/** The file of `repo` whose path or last component is `wanted`, else `null`. */
export function fileOf(repo: RepoHit, wanted: string): HubFile | null {
  const name = leaf(wanted);
  const files = modelFiles(repo);
  return files.find((file) => file.path === wanted) ?? files.find((file) => leaf(file.path) === name) ?? null;
}

const WINDOWS_DRIVE = /^[A-Za-z]:\//;

/** A path as a file is named on this PC: either slash, and on a Windows drive any case. */
function fileName(path: string): string {
  const slashes = path.replaceAll('\\', '/');
  return WINDOWS_DRIVE.test(slashes) ? slashes.toLowerCase() : slashes;
}

/**
 * The file to start on: the one a suggestion names when the repository has it, else the quant the
 * library chose for this PC unless it is `here` already, else none (nothing fits, or what fits is on
 * this PC: the person decides, knowing that).
 */
export function startFile(repo: RepoHit, wanted: string | null, here: (file: HubFile) => boolean = () => false): HubFile | null {
  const named = wanted === null ? null : fileOf(repo, wanted);
  if (named !== null) return named;
  const chosen = repo.fit?.chosen ?? null;
  const file = chosen === null ? null : fileOf(repo, chosen.path);
  // A version that is already on this PC is no download to start on.
  return file === null || here(file) ? null : file;
}

/** The catalog's cards, as far as a file of a repository is concerned. */
interface CardFile {
  readonly artifact: string;
  readonly model_ref?: string | null | undefined;
}

/**
 * Whether `file` of `repo` is already a card on this PC: a card that names the repository and whose
 * file ends in the file's path, component by component (the library's own `available_row`).
 */
export function isOnThisPc(models: readonly CardFile[], repo: string, file: HubFile): boolean {
  return models.some((model) => {
    if (model.model_ref !== repo) return false;
    const artifact = model.artifact.replaceAll('\\', '/');
    const wanted = `/${file.path.replaceAll('\\', '/')}`;
    // A Windows drive names its files in any case; elsewhere the case is the name's.
    return WINDOWS_DRIVE.test(artifact) ? artifact.toLowerCase().endsWith(wanted.toLowerCase()) : artifact.endsWith(wanted);
  });
}

/** The quantisation of a file in words a person knows, else the file's own name. */
export function quantOf(file: HubFile): string {
  return file.quant ?? file.path.replace(/\.(?:gguf|basalt|ninfer|strata)$/i, '');
}

/** What stops a download of `file` before it starts; `null` when nothing does. */
const INKLING_FILES = new Map(strataInklingPins.trim().split(/\r?\n/).map((line) => {
  const [name, bytes, digest] = line.split(' ');
  return [name, { bytes: Number(bytes), digest }] as const;
}));

export function strataInklingFile(file: HubFile | null): boolean {
  if (file === null) return false;
  const pin = INKLING_FILES.get(file.path.split('/').at(-1));
  return pin?.bytes === file.bytes && pin.digest === file.sha256;
}

const FREETOKEN_GGUF = new Set(freeTokenArchitectures.trim().split(/\r?\n/));
export type Block = 'changedBuild' | 'freetokenArchitecture' | 'noEngine' | 'noLicence' | 'noChecksum' | 'strataOther' | 'strataOwnPath' | 'strataInklingFile' | 'strataQwen4Pack' | 'strataQwen4Gguf';

export const BLOCK_KEY: Readonly<Record<Block, MessageKey>> = {
  freetokenArchitecture: 'models.fit.freetokenArchitecture',
  noEngine: 'hf.block.noEngine',
  noLicence: 'hf.block.noLicence',
  noChecksum: 'hf.block.noChecksum',
  changedBuild: 'hf.block.changedBuild',
  strataInklingFile: 'hf.block.strataInklingFile',
  strataQwen4Pack: 'hf.block.strataQwen4Pack',
  strataQwen4Gguf: 'models.addSheet.strata.qwen4_gguf',
  strataOther: 'hf.block.strataOther',
  strataOwnPath: 'hf.block.strataOwnPath',
};

/** The architecture of the models Strata packs (`backends::strata_own::PACK_ARCHITECTURE`). */
const STRATA_ARCHITECTURE = 'qwen4exp';
/** The other models its separate engines read as they are. */
const STRATA_NATIVE: ReadonlySet<string> = new Set(['inkling2_loop', 'muse-glimmer']);
/** Qwen3.6-35B-A3B, which Strata runs only on its own path (`OWN_PATH_ARCHITECTURE`). */
const STRATA_OWN_PATH = 'qwen35moe';

/**
 * Whether Strata cannot run the repository's model, judged **before** the download by the
 * architecture the hub read from its GGUF header (the rule `strata_own` applies to the file after it):
 * `null` for another engine, for a model Strata packs, and where the hub states no architecture
 * (`strataUnknown` says so then).
 */
export function strataBlockOf(repo: RepoHit, engine: string | null): Block | null {
  if (engine !== 'strata') return null;
  if (/qwen4-35b-a3b/i.test(repo.repo)) return repo.repo.toLowerCase().endsWith('-strata') ? 'strataQwen4Pack' : 'strataQwen4Gguf';
  if (repo.architecture === null) return null;
  if (STRATA_NATIVE.has(repo.architecture)) return null;
  if (repo.architecture === STRATA_ARCHITECTURE) return null;
  return repo.architecture === STRATA_OWN_PATH ? 'strataOwnPath' : 'strataOther';
}

/** For Strata, the hub states no architecture: whether Strata runs the file is known only once it is here. */
export function strataUnknown(repo: RepoHit, engine: string | null): boolean {
  return engine === 'strata' && repo.architecture === null;
}

/**
 * The reason a download is not offered: the card records no licence (the library refuses it with
 * words), the hub publishes no checksum for the file (it could not be verified), or no engine is
 * installed to register the file with afterwards. A gated repository is not a block: whether a
 * token that was given access is stored is the keyring's to say, and the refusal arrives in words.
 */
export function blockOf(repo: RepoHit, file: HubFile | null, hasEngine: boolean, engine: string | null = null, review?: 'matched' | 'changed' | null): Block | null {
  if (repo.licence === null || repo.licence.trim() === '') return 'noLicence';
  if (file !== null && (file.sha256 === null || file.sha256 === '')) return 'noChecksum';
  if (file !== null && /^Qwen4-35B-A3B-(Compact|Balanced|Ultra)(-.+)?\.strata$/i.test(leaf(file.path))) return 'strataQwen4Pack';
  if (!hasEngine) return 'noEngine';
  if (review === 'changed') return 'changedBuild';
  // The Hub can report metadata from another file (e.g. a LoRA in the same repository).
  // Reviewed hashes identify the selected model itself on this engine.
  if (review === 'matched') return null;
  if (engine === 'strata' && file !== null && /qwen4-35b-a3b/i.test(`${repo.repo}/${file.path}`)) {
    if (file.parts.length === 2 && /-00001-of-00002\.gguf$/i.test(file.path) && repo.architecture === STRATA_ARCHITECTURE) return null;
    if (file.path.endsWith('.gguf')) return 'strataQwen4Gguf';
  }
  if (engine === 'freetoken' && repo.architecture && !FREETOKEN_GGUF.has(repo.architecture)) return 'freetokenArchitecture';
  if (engine === 'strata' && file !== null && (repo.architecture?.startsWith('inkling2') || /inkling|\.strata$/i.test(file.path))) {
    return strataInklingFile(file) ? null : 'strataInklingFile';
  }
  return strataBlockOf(repo, engine);
}

/** The files that cannot be chosen, each with its own reason: a file with no published checksum. */
export function fileBlock(file: HubFile): Block | null {
  return file.sha256 === null || file.sha256 === '' ? 'noChecksum' : null;
}

/**
 * Whether the file is larger than what the library judged this PC by (the card and the system memory
 * together, less what it keeps free): a download of it needs the person's explicit word.
 * `false` where the library judged nothing.
 */
export function tooLarge(repo: RepoHit, file: HubFile): boolean {
  const budget = repo.fit?.budget ?? null;
  const reserve = repo.fit?.reserve_bytes ?? 0;
  return budget !== null && budget.bytes > 0 && file.bytes > Math.max(0, budget.bytes - reserve);
}

/** One file a download fetches, and the row it adds once it is in place (`null`: none). */
export interface PartDownload {
  readonly file: string;
  readonly sha256: string;
  readonly add: DownloadAdd | null;
}

/**
 * The downloads one choice is: the file itself, or every part of a split model with the first part
 * last, so that the row is added (it names the first part, which the engine is given) only once every
 * part is in place. `null` when a part publishes no checksum: it could not be verified.
 */
export function downloadsOf(file: HubFile, add: DownloadAdd): readonly PartDownload[] | null {
  if (file.parts.length === 0) return file.sha256 === null ? null : [{ file: file.path, sha256: file.sha256, add }];
  const [first, ...rest] = file.parts;
  if (first === undefined) return null;
  const ordered = [...rest, first];
  if (ordered.some((part) => part.sha256 === null)) return null;
  return ordered.map((part) => ({ file: part.path, sha256: part.sha256 ?? '', add: part === first ? add : null }));
}

// --- a download job -------------------------------------------------------------------------------

export type Stage = 'starting' | 'downloading' | 'verifying' | 'publishing';

const RUNNING: readonly JobSnapshot['status'][] = ['queued', 'running'];

/** Whether the job has not ended. */
export function isRunning(job: JobSnapshot): boolean {
  return RUNNING.includes(job.status);
}

/** Where a running (or failed) download is: the library's stages, folded to the four a person sees. */
export function stageOf(job: JobSnapshot): Stage {
  switch (job.stage) {
    case 'downloading':
      return 'downloading';
    case 'verifying':
      return 'verifying';
    case 'publishing':
    case 'complete':
      return 'publishing';
    default:
      return 'starting';
  }
}

/** 0 to 100, or `null` while the size is not known. */
export function percentOf(job: JobSnapshot): number | null {
  if (job.progress === null) return null;
  return Math.min(100, Math.max(0, Math.round(job.progress * 100)));
}

/** How a download that did not succeed ended. The deletion claims follow the library's own stages. */
export type Ending =
  /** The person cancelled: the partial is deleted. */
  | 'cancelled'
  /** The bytes arrived and failed the check (or it could not be run): the file was deleted. */
  | 'checksum'
  /** The file is verified and could not be moved to its place: it is kept, and the words say where. */
  | 'placing'
  /** The transfer stopped: dropped connection, no room, a size that disagreed. */
  | 'transfer'
  /** Nothing was asked for: no licence, gated, the name is taken, a path the system will not open. */
  | 'refused'
  /** Nothing was asked for because the file is already in the models folder: it can be added as it is. */
  | 'here';

/**
 * The file in the models folder that a refused download asked for (`model_file_here`, the result of
 * the failed job), `null` for any other end. The window adds it as it is and names it by its file name
 * alone: the folder it is in is the person's own.
 */
export function fileHere(job: JobSnapshot): string | null {
  if (job.status !== 'failed' || typeof job.result !== 'object' || job.result === null) return null;
  const code: unknown = Reflect.get(job.result, 'error_code');
  const path: unknown = Reflect.get(job.result, 'path');
  return code === 'model_file_here' && typeof path === 'string' && path !== '' ? path : null;
}

/**
 * The card whose model is the file `path`, so that a download that found its file says which card
 * it is before anything is added; `null` when no card names it. The library's refusal of a second
 * card (`model_file_taken`) stays the rule: this only lets the panel say it first.
 */
export function cardOfFile<T extends { readonly artifact: string; readonly key: string }>(models: readonly T[], path: string): T | null {
  const wanted = fileName(path);
  return models.find((model) => model.artifact !== '' && fileName(model.artifact) === wanted) ?? null;
}

export function endingOf(job: JobSnapshot): Ending {
  if (job.status === 'cancelled') return 'cancelled';
  if (fileHere(job) !== null) return 'here';
  switch (stageOf(job)) {
    case 'verifying':
      return 'checksum';
    case 'publishing':
      return 'placing';
    case 'downloading':
      return 'transfer';
    case 'starting':
      return 'refused';
  }
}

/** The words a failed job carries: its error, else its message. */
export function jobWords(job: JobSnapshot): string {
  return (job.error ?? job.message).trim();
}

/**
 * The repository and the file a download job is for, read from its label (`Download <file> of
 * <repo>`, the library's own). Only used to name a download the window did not start itself, one
 * that is still running when the panel is opened again.
 */
export function labelParts(label: string): { readonly file: string; readonly repo: string } | null {
  const match = /^Download (\S+) of (\S+)$/.exec(label.trim());
  const file = match?.[1];
  const repo = match?.[2];
  return file === undefined || repo === undefined ? null : { file, repo };
}

/** The newest download that is still running: what a panel that was closed picks up again. */
export function runningDownload(jobs: readonly JobSnapshot[]): JobSnapshot | null {
  return jobs.find((job) => isRunning(job) && labelParts(job.label) !== null) ?? null;
}

// --- the file becomes a model ---------------------------------------------------------------------

/** What the engine picker and the catalog need to register a verified file. */
export interface RegisterInput {
  /** The engine the person chose for the file, `null` for the first that reads it. */
  readonly engine?: string | null;
  readonly path: string;
  readonly file?: string;
  readonly repo: string;
  readonly runtimes: readonly RuntimeRegistration[];
  readonly support: readonly FormatSupport[];
  readonly taken: ReadonlySet<string>;
}

/**
 * The runtime a downloaded file is added to: the one of the engine the person chose (the wizard's
 * engine step, Strata among them, which packs the file when it is added), else the first that reads it.
 */
export function runtimeOf(file: string, input: { readonly runtimes: readonly Pick<RuntimeRegistration, 'id' | 'backend'>[]; readonly support: readonly FormatSupport[]; readonly engine?: string | null }): string {
  const suffix = file.toLowerCase().split('.').at(-1);
  const formats = suffix === 'strata' ? ['strata_pack'] : suffix === 'basalt' ? ['basalt_pack'] : suffix === 'ninfer' ? ['ninfer_artifact'] : ['gguf', 'gguf_single', 'gguf_pack'];
  const installed = input.runtimes.filter((r) => input.engine == null || input.engine === r.backend);
  return installed.find((r) => formats.some((format) => readsFormat(input.support, r.backend, format)))?.id ?? '';
}

/** What the row of a download needs: the file as the hub names it, the engines and the keys that are taken. */
export interface AddInput {
  readonly repo?: string;
  /** The engine the person chose for the file, `null` for the first that reads it. */
  readonly engine?: string | null;
  /** The file's path inside the repository, as the listing names it. */
  readonly file: string;
  readonly runtimes: readonly RuntimeRegistration[];
  readonly support: readonly FormatSupport[];
  readonly taken: ReadonlySet<string>;
}

// A resumed download can register without the search panel or its filtered list of runtimes.
function artifactRuntimes(input: AddInput | RegisterInput): readonly RuntimeRegistration[] {
  const pack = reviewedRelease(input.repo, input.file ?? null, input.engine ?? null, input.runtimes)
    ?? basaltPackRelease(input.repo, input.file ?? null, input.engine ?? null, undefined);
  return pack === null ? input.runtimes : releaseRuntimes(input.runtimes, pack);
}

/**
 * The row a download asks the library to add once the file is in place (`DownloadAdd`): the file's own
 * name, an engine that reads it, the default memory, and a key no row has now. `null` when no engine is
 * installed to write the row with; the panel does not offer a download it could not add.
 */
export function addDraft(input: AddInput): DownloadAdd | null {
  const name = reviewedRelease(input.repo, input.file, input.engine ?? null, input.runtimes)?.label ?? nameFrom(input.file);
  const runtimeId = runtimeOf(input.file, { ...input, runtimes: artifactRuntimes(input) });
  const draft = draftOf({ path: input.file, name, runtimeId, context: DEFAULT_CONTEXT }, input.runtimes, input.taken);
  if (draft === null) return null;
  const defaults = releaseDefaults(draft.backend, input.repo, input.file);
  return { key: draft.key, display_name: draft.display_name, backend: draft.backend, runtime_id: draft.runtime_id, context: defaults?.context ?? draft.context, fields: defaults?.fields ?? {} };
}

/** The draft of `register_model` for a downloaded file: its own name, this repository, in place. */
export function registerDraft(input: RegisterInput): ModelDraft | null {
  const name = reviewedRelease(input.repo, input.file ?? null, input.engine ?? null, input.runtimes)?.label ?? nameFrom(input.path);
  const runtimeId = runtimeOf(input.path, { ...input, runtimes: artifactRuntimes(input) });
  const form = { path: input.path, name, runtimeId, context: DEFAULT_CONTEXT };
  const draft = draftOf(form, input.runtimes, input.taken);
  return draft === null ? null : { ...draft, model_ref: input.repo, ...releaseDefaults(draft.backend, input.repo, input.file ?? '') };
}

// --- how a repository sits on this PC ---------------------------------------------------------------


export type FitKind =
  /** The chosen quant fits the card. */
  | 'gpu'
  /** The chosen quant fits only because system memory is counted (no card, or one the file outgrows). */
  | 'system'
  /** No quant fits the card, but the smallest fits the card and system memory together. */
  | 'spill'
  /** Nothing the repository publishes fits, not even with system memory. */
  | 'none'
  /** The search did not say what this PC holds, so no quant was chosen. */
  | 'unknown'
  /** The repository would not answer, so there are no files to judge. */
  | 'unread'
  /** The hub files it under a task that is not text (speech, embeddings): nothing here serves it. */
  | 'unsupported'
  /** A model folder whose shipped setup entry places it on this PC (its own figures, measured, no file's size). */
  | 'folderYes'
  /** A model folder whose shipped setup entry does not place it on this PC. */
  | 'folderNo'
  /** A model folder the rule of the memory check, worked out from the listing's file sizes, places on this PC (not measured). */
  | 'folderLikely'
  /** A model folder the same rule does not place on this PC. */
  | 'folderUnlikely'
  /** A model folder no verdict is made for: the PC states no memory to judge by. */
  | 'folderUnknown';

export interface RepoFit {
  readonly kind: FitKind;
  /** The bar in GB: the chosen (or, when nothing fits, the smallest) file, placed on the card first. */
  readonly gpuGb: number;
  readonly ramGb: number;
  readonly doesNotFit: boolean;
  /** The file the verdict is about. */
  readonly file: HubFile | null;
}

/**
 * Where the chosen quant of a repository sits next to the card. The library chose it (the largest
 * quant under the memory the inventory states, with room kept for the cache); this only draws that
 * choice against the card the dashboard reports, and does not judge again. With none chosen, the
 * smallest quant is drawn: "too big for this PC" only past the card and the system memory
 * (`ramGb`) together, as a launch that keeps part of the weights there runs it.
 */
export function repoFit(repo: RepoHit, gpuGb: number | null, ramGb: number | null = null): RepoFit {
  if (repo.task !== null) return { kind: 'unsupported', gpuGb: 0, ramGb: 0, doesNotFit: false, file: null };
  if (isModelFolder(repo)) return folderFit(repo.model_folder);
  const models = modelFiles(repo);
  if (models.length === 0) return { kind: 'unread', gpuGb: 0, ramGb: 0, doesNotFit: false, file: null };
  if (repo.fit === null) return { kind: 'unknown', gpuGb: 0, ramGb: 0, doesNotFit: false, file: null };
  const chosen = repo.fit.chosen;
  if (chosen !== null) {
    const sizeGb = chosen.bytes / BYTES_PER_GIB;
    if (gpuGb !== null && sizeGb <= gpuGb) return { kind: 'gpu', gpuGb: sizeGb, ramGb: 0, doesNotFit: false, file: chosen };
    const onCard = gpuGb ?? 0;
    return { kind: 'system', gpuGb: onCard, ramGb: Math.max(0, sizeGb - onCard), doesNotFit: false, file: chosen };
  }
  const smallest = models.reduce((least, file) => (file.bytes < least.bytes ? file : least));
  const sizeGb = smallest.bytes / BYTES_PER_GIB;
  const onCard = Math.min(gpuGb ?? 0, sizeGb);
  const rest = Math.max(0, sizeGb - onCard);
  if (gpuGb !== null && ramGb !== null && rest <= ramGb) return { kind: 'spill', gpuGb: onCard, ramGb: rest, doesNotFit: false, file: smallest };
  return { kind: 'none', gpuGb: onCard, ramGb: rest, doesNotFit: true, file: smallest };
}

/**
 * The verdict of a folder as the search states it: whether it runs on this PC, and whether that is the
 * shipped entry's own figure (`measured`) or the rule of the memory check worked out from the listing
 * (`estimated`). An answer without `fit` (an older shell) has the shipped entry's own `setup.runs`.
 */
export function folderVerdictOf(folder: ModelFolder): FolderFit {
  return folder.fit ?? { runs: folder.setup?.runs ?? null, basis: folder.setup === null ? 'estimated' : 'measured' };
}

/**
 * A model folder has no quant to choose and no file whose size could be set against the card, so no
 * verdict is made from one file's size: the verdict is the library's, measured where a shipped setup
 * entry sets this very repository up and estimated from the folder's file sizes anywhere else.
 */
function folderFit(folder: ModelFolder): RepoFit {
  const { runs, basis } = folderVerdictOf(folder);
  const kind: FitKind =
    runs === null ? 'folderUnknown' : basis === 'measured' ? (runs ? 'folderYes' : 'folderNo') : runs ? 'folderLikely' : 'folderUnlikely';
  return { kind, gpuGb: 0, ramGb: 0, doesNotFit: runs === false, file: null };
}

/** Whether a result draws the fit bar: a model folder has no bar, which would compare one file. */
export function showsBar(fit: RepoFit): boolean {
  return !fit.kind.startsWith('folder');
}

/** The system memory in GB from what the dashboard or the hardware probe reports; `null` when neither does. */
export function ramGbOf(dashboardMib: number | null | undefined, probeBytes: number | null | undefined): number | null {
  if (dashboardMib != null) return dashboardMib / 1024;
  return probeBytes == null ? null : probeBytes / 1024 ** 3;
}

/** The card's size in GB from what the dashboard or the hardware probe reports; `null` when neither does. */
export function gpuGbOf(dashboardMib: number | null | undefined, probeMib: number | null | undefined): number | null {
  const mib = dashboardMib ?? probeMib ?? null;
  return mib === null ? null : mib / 1024;
}
