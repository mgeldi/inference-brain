// The model card archive, as data: when a card may be archived, which files the dialog says go and
// which stay (D1), which origin the card offers for "download again" (D3), and the actions the
// window sends. Pure, so a test reads the plan and the words of a card without drawing it.
//
// # The plan (the dialog before the write)
//
// `ArchiveModel` of the product service deletes the row's artifact and answers with the files it
// deleted and the ones it kept. It has no dry run, so the window works the plan out of the snapshot
// it already holds: the row's own file and its size, the other **live** rows that name the same
// file, and the model folder the catalog edits. What it shows is therefore an **estimate** — the
// catalog's word on the row's files, not a scan of the disk — and `ArchiveDialog` says so beside the
// list (`archive.estimate`). The service is the one that deletes, and its result names what really
// went; the archive's words come from the job, not from this plan.
//
// # The refusals the entry shows
//
// The service refuses the catalog's default, its fallback, the model that runs and a row that is
// archived already. The entry is not hidden for those three: it is disabled with the reason
// (`gateOf`), the rule every menu of this window holds.
//
// # The origin (D3)
//
// A row of a download carries `[models.source]`, and the archived card is asked again from it. An
// older card names nothing, so `originFromHint` reads the row's `hint` for a `huggingface.co/…` URL
// or an `owner/repo` that reads like a GGUF repository; a person confirms the finding with a
// checkbox before it is written, and nothing is written when the hint names no repository.
import type { ArchiveSource, ModelRow, ModelSource, ProductAction } from '../../api';
import { isLoaded } from './remove';
import type { ModelItem } from './items';

/** The file of an artifact the archive deletes. */
export interface PlanFile {
  /** The name as the row's `file` says it, under the model folder. */
  readonly path: string;
  /** Its bytes; `null` when the catalog says none (a file that is not on this PC). */
  readonly bytes: number | null;
  /** A work folder the model's preparation made (`<key>.prepared`), not a file of the model. */
  readonly prepared?: boolean;
}

/** A file of the row on this PC as the catalog summary lists it (`ModelSummary::files`). */
export interface ServedFile {
  readonly path: string;
  readonly bytes: number;
  readonly prepared: boolean;
}

/** Why the archive left a file where it was: another live card uses it, it lies outside the model
 *  folder, or it was already gone. The three words of the service's result (`archiving.rs`). */
export type KeptWhy = 'shared' | 'outside' | 'gone';

/** A file the archive leaves, with the reason and the cards that use it. */
export interface KeptFile {
  readonly path: string;
  readonly bytes: number | null;
  readonly why: KeptWhy;
  /** The names of the live cards that use the file (D1); empty for the other two reasons. */
  readonly cards: readonly string[];
}

/** What one archive is asked to do: the files it deletes, the files it leaves, and the total. */
export interface ArchivePlan {
  readonly delete: readonly PlanFile[];
  readonly keep: readonly KeptFile[];
  /** The bytes the plan says this archive frees. */
  readonly freed: number;
}

/** The rows whose file is the same file as `row`'s, by their key: the D1 question, asked of the
 *  served list. A row of an engine that fetches its own weights names no file and shares nothing. */
function usersOf(row: ModelRow, rows: readonly ModelRow[]): readonly ModelRow[] {
  const named = row.file.trim();
  if (named === '') return [];
  return rows.filter((other) => other.key !== row.key && !isArchived(other) && other.file.trim() === named);
}

/** Whether the row is archived: the state is the table `[models.archive]`, and the daemon says it. */
function isArchived(row: ModelRow): boolean {
  return row.availability === 'archived';
}

/** The origin of a row, as the catalog recorded it (`[models.source]`). */
export function sourceOf(row: ModelRow): ModelSource | null {
  return row.source ?? null;
}

/** The names a plan shows for a file: the row's `file` is under the model folder, and a Windows
 *  spelling of it is cut at the same place. The window never shows a machine path it invented. */
function shownPath(file: string, modelDir: string): string {
  const named = file.trim();
  if (named === '') return '';
  if (!named.startsWith('/') && !/^[A-Za-z]:[\\/]/.test(named)) return named;
  const base = modelDir.trim();
  if (base !== '' && (named === base || named.startsWith(`${base}/`) || named.startsWith(`${base}\\`))) {
    return named.slice(base.length + 1);
  }
  // An absolute path outside the folder the catalog edits: shown as it stands, it is never deleted.
  return named;
}

/** `true` when `path` lies outside `modelDir` as text: an absolute path the folder does not hold. */
function outsideModelDir(path: string, modelDir: string): boolean {
  const absolute = path.startsWith('/') || /^[A-Za-z]:[\\/]/.test(path);
  if (!absolute) return false;
  const base = modelDir.trim();
  return base === '' ? true : !(path === base || path.startsWith(`${base}/`) || path.startsWith(`${base}\\`));
}

/**
 * The plan of one archive: the row's own files and the work folders its preparation made, and the
 * files that stay — shared with a live card (D1), outside the model folder, or already gone. `files`
 * is the catalog summary's list (`ModelSummary::files`): every shard of a split GGUF with its bytes
 * and the `<key>.prepared` folder the archive deletes with the model (the colleague's dialog listed
 * shard 1 of 2 and said nothing was deleted while the 1.4 GB pack went). Without it (an older
 * service) the row's file stands for itself with `artifact_bytes`, the daemon's total.
 */
export function planOf(item: ModelItem, rows: readonly ModelRow[], modelDir: string, files: readonly ServedFile[] = []): ArchivePlan {
  const model = modelPlan(item.row, rows, modelDir, files.filter((file) => !file.prepared));
  const work = files.filter((file) => file.prepared).map((file): PlanFile => ({ path: shownPath(file.path, modelDir), bytes: file.bytes, prepared: true }));
  return { delete: [...model.delete, ...work], keep: model.keep, freed: work.reduce((total, file) => total + (file.bytes ?? 0), model.freed) };
}

/** The plan of the model's own files: each shard the summary lists, else the row's file with its total. */
function modelPlan(row: ModelRow, rows: readonly ModelRow[], modelDir: string, shards: readonly ServedFile[]): ArchivePlan {
  const named = row.file.trim();
  if (named === '') return { delete: [], keep: [], freed: 0 };
  if (!row.artifact_available) {
    return { delete: [], keep: [{ path: shownPath(named, modelDir), bytes: null, why: 'gone', cards: [] }], freed: 0 };
  }
  const parts: readonly PlanFile[] =
    shards.length === 0 ? [{ path: shownPath(named, modelDir), bytes: row.artifact_bytes }] : shards.map((shard) => ({ path: shownPath(shard.path, modelDir), bytes: shard.bytes }));
  const shared = usersOf(row, rows);
  if (shared.length > 0) {
    const cards = shared.map((other) => (other.display_name === '' ? other.key : other.display_name));
    return { delete: [], keep: parts.map((part) => ({ ...part, why: 'shared', cards })), freed: 0 };
  }
  if (outsideModelDir(named, modelDir)) {
    return { delete: [], keep: parts.map((part) => ({ ...part, why: 'outside', cards: [] })), freed: 0 };
  }
  return { delete: parts, keep: [], freed: parts.reduce((total, part) => total + (part.bytes ?? 0), 0) };
}

/** The three reasons the archive entry is held back, and the word beside it. */
export type ArchiveBlock = 'default' | 'fallback' | 'running';

export type ArchiveGate = { readonly can: true } | { readonly can: false; readonly block: ArchiveBlock };

/**
 * Whether this card may be archived: the service's own refusals, read of the snapshot. A row that is
 * archived already has no entry to show (the menu of an archived card is made of its three actions).
 */
export function gateOf(item: ModelItem, fallbackKey: string | null): ArchiveGate {
  if (item.isDefault) return { can: false, block: 'default' };
  if (fallbackKey !== null && item.key === fallbackKey) return { can: false, block: 'fallback' };
  if (isLoaded(item)) return { can: false, block: 'running' };
  return { can: true };
}

/** The menu's word for a reason the entry is disabled. */
export const BLOCK_LABEL = {
  default: 'models.archive.reasonDefault',
  fallback: 'models.archive.reasonFallback',
  running: 'models.archive.reasonRunning',
} as const;

/** `ProductAction::ArchiveModel`: the card stays, the files go, and a confirmed origin is written. */
export function archiveAction(key: string, source: ArchiveSource | null): ProductAction {
  return { action: 'archive_model', key, source };
}

/** `ProductAction::ArchiveModels`: the rows whose file is already gone, in one write. */
export function archiveAllAction(keys: readonly string[]): ProductAction {
  return { action: 'archive_models', keys: [...keys] };
}

/** `ProductAction::UnarchiveModel`: the card is a model again, once its file is there. */
export function unarchiveAction(key: string): ProductAction {
  return { action: 'unarchive_model', key };
}

/** `ProductAction::EditModel` with the row's `file` set to a file the person chose. */
export function setFileAction(key: string, file: string): ProductAction {
  return { action: 'edit_model', key, fields: { file } };
}

/** The origin of an archived row, as "download again" asks for it: the repository, the file and the
 *  digest the hub published. A source of several files is downloaded one at a time, the first of
 *  them first; a source with no digest sends `null` and the download verifies against the digest
 *  the hub publishes for that file. */
export function downloadSource(source: ModelSource): { readonly repo: string; readonly file: string; readonly sha256: string | null } | null {
  const repo = source.repo.trim();
  const file = source.files.find((name) => name.trim() !== '')?.trim() ?? '';
  if (repo === '' || file === '') return null;
  const index = source.files.indexOf(file);
  const digest = index >= 0 ? (source.sha256[index] ?? '') : '';
  return { repo, file, sha256: digest === '' ? null : digest };
}

/** The origin of `source` as the archive action writes it: the same table the download recorded. */
export function sourceOfRecorded(source: ModelSource): ArchiveSource {
  return { repo: source.repo, revision: source.revision, files: [...source.files], sha256: [...source.sha256] };
}

/** The origin the dialog offers: what the card records, what its hint names (confirmed), or nothing. */
export type Origin =
  | { readonly kind: 'recorded'; readonly source: ModelSource }
  | { readonly kind: 'proposed'; readonly repo: string; readonly fromUrl: boolean }
  | { readonly kind: 'none' };

/**
 * The origin of a card for the archive dialog (D3): the recorded `[models.source]` first; with none,
 * the repository its `hint` names, which the person confirms before it is written; with neither, no
 * origin, and the card comes back through "Choose file…" only.
 */
export function originOf(item: ModelItem): Origin {
  const recorded = sourceOf(item.row);
  if (recorded !== null && recorded.repo.trim() !== '') return { kind: 'recorded', source: recorded };
  const found = originFromHint(item.row.hint);
  return found === null ? { kind: 'none' } : { kind: 'proposed', repo: found.repo, fromUrl: found.fromUrl };
}

/** The word a repository of the hint carries: `GGUF` in its name says what kind of repository it is. */
const GGUF_MARK = /gguf/i;

/** A `huggingface.co/<owner>/<repo>` URL: the host and the two path parts of it. */
const HUB_URL = /huggingface\.co\/([\w.-]+)\/([\w.-]+)/i;
/** A bare `owner/repo`: two names with no space between them, at a word boundary. */
const OWNER_REPO = /(?:^|[\s(,])([A-Za-z0-9._-]+)\/([A-Za-z0-9._-]+)(?=$|[\s),.])/;

/**
 * The origin the card's `hint` names (D3): a `huggingface.co/<owner>/<repo>` URL, or an
 * `owner/repo` that reads like a GGUF repository. `null` for a hint that names nothing. The finding
 * is a proposal: the person confirms it with a checkbox before the archive writes it.
 */
export function originFromHint(hint: string): { readonly repo: string; readonly fromUrl: boolean } | null {
  const text = hint.trim();
  if (text === '') return null;
  const url = HUB_URL.exec(text);
  const found = url ?? OWNER_REPO.exec(text);
  const owner = found?.[1];
  const name = found?.[2];
  if (owner === undefined || name === undefined) return null;
  const repo = clean(`${owner}/${name}`);
  const fromUrl = url !== null;
  // A URL names a repository of the hub and needs no further mark. A bare pair names a GGUF
  // repository only when its own name says so, which is the design's rule.
  return fromUrl || GGUF_MARK.test(repo) ? { repo, fromUrl } : null;
}

/** The name of a repository, cut of the punctuation a sentence hangs it on. */
function clean(repo: string): string {
  return repo.replace(/[.,;:!?)]+$/, '').trim();
}

/** The plan's bytes: what the archive frees, and `null` when the plan has no file with a size. */
export function planBytes(plan: ArchivePlan): number | null {
  const stated = plan.delete.filter((file) => file.bytes !== null);
  if (stated.length === 0) return plan.freed;
  return stated.reduce((total, file) => total + (file.bytes ?? 0), 0);
}
