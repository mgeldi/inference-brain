// Taking a model out of the list: whether a row may be removed, and whether its file can go with it.
// Pure: the row says what it is, this says what the menu and the dialog offer. The product service
// removes the entry from the catalog and, when asked, the file the entry names; it does not look at
// the daemon, so the window holds back a model the daemon has loaded.
import type { ProductAction, ProductSnapshot } from '../../api';
import type { LiveKind } from '../../app/liveState';
import type { ModelItem } from './items';

/** The states in which the daemon holds the model as its own: running, on its way up, saved for a wake-up, or put aside for a lease. */
const HELD: readonly LiveKind[] = ['ready', 'loading', 'restoring', 'sleeping', 'lent'];

/** Whether the model is loaded right now, or run by the approval sidecar. A failed start holds nothing. */
export function isLoaded(item: ModelItem): boolean {
  return item.approval || (item.live !== null && HELD.includes(item.live.kind));
}

/** What the menu says of the entry: it can be chosen, or it is held back until the model is unloaded. */
export type RemoveState = { readonly kind: 'ready' } | { readonly kind: 'loaded' };

export function removeStateOf(item: ModelItem): RemoveState {
  return isLoaded(item) ? { kind: 'loaded' } : { kind: 'ready' };
}

/** The file of a row the dialog may offer to delete, with its size when the daemon says it. */
export interface ModelFile {
  /** Every part of the model file together: the daemon's `artifact_bytes` sums all shards. */
  readonly bytes: number | null;
  /** How many files the model is: the shards of a split GGUF (`name-00001-of-00003.gguf`), else 1. */
  readonly parts: number;
  /** Whether the row's arguments name a folder the preparation made (`….prepared`), which goes too. */
  readonly prepared: boolean;
}

const SHARD = /-\d{5}-of-(\d{5})\.gguf$/i;
const PREPARED = /\.prepared([\\/]|$)/i;
const namesPrepared = (args: readonly unknown[]): boolean => args.some((arg) => typeof arg === 'string' && PREPARED.test(arg));

/**
 * The file that goes with the entry when the person asks for it, or `null` when there is none to
 * offer. The service deletes every member the catalog row owns (`remove_files.rs`): every shard of a
 * split model, the prepared folder its arguments name, and the download folders left empty. A row
 * whose weights are not on this PC offers no file (`leavesPrepared` says what else is left). `args` are the row's arguments as the saved catalog states them.
 */
export function deletableFile(item: ModelItem, args: readonly unknown[] = []): ModelFile | null {
  const { row } = item;
  if (!row.artifact_available || row.file === '') return null;
  const total = SHARD.exec(row.file)?.[1];
  return {
    bytes: item.fit.sizeBytes ?? row.artifact_bytes ?? null,
    parts: total === undefined ? 1 : Math.max(1, Number(total)),
    prepared: namesPrepared(args),
  };
}

/**
 * Whether the row's file is gone (deleted or moved by hand) but its arguments still name the folder
 * that was prepared for its engine, which can be as large as the model. An archived card's went with
 * the archive.
 */
export function leavesPrepared(item: ModelItem, args: readonly unknown[]): boolean {
  return !item.row.artifact_available && item.row.file !== '' && !item.archived && namesPrepared(args);
}

/** The roles that dispatch to `key`, in name order: they name a job of this model, and go with it. */
export function rolesOf(roles: Readonly<Record<string, { readonly model: string }>>, key: string): readonly string[] {
  return Object.keys(roles)
    .filter((name) => roles[name]?.model === key)
    .sort();
}

/** The arguments of catalog row `key` as the saved catalog states them; empty when it states none. */
export function catalogArgsOf(product: ProductSnapshot | null, key: string): readonly unknown[] {
  const args = product?.catalog.models.find((row) => row.key === key)?.fields.args;
  return Array.isArray(args) ? args : [];
}

/** The picture reader a row names: its `mmproj` key, else the last raw `--mmproj` argument (`--mmproj=path` too). */
function readerNamed(fields: Readonly<Record<string, unknown>>): string | null {
  const key = fields.mmproj;
  if (typeof key === 'string' && key !== '') return key;
  const args = Array.isArray(fields.args) ? fields.args.filter((arg): arg is string => typeof arg === 'string') : [];
  let named: string | null = null;
  args.forEach((arg, at) => {
    const [name = '', inline] = arg.split(/=(.*)/s);
    if (name === '--mmproj' || name === '-mm') named = inline ?? args[at + 1] ?? named;
  });
  return named;
}

/** Whether `path` is one the product's own folder holds: relative (under it), or absolute and inside it. */
function inside(path: string, folder: string): boolean {
  const absolute = /^([A-Za-z]:)?[\\/]/.test(path);
  const slashes = (text: string): string => text.replaceAll('\\', '/').replace(/\/+$/, '');
  return !absolute || slashes(path).startsWith(`${slashes(folder)}/`);
}

/**
 * Whether the model's picture reader goes with the model file: the row names one that lies in the
 * models folder, and the service deletes it unless another row names it too (`remove_files.rs`).
 */
export function readerGoes(product: ProductSnapshot | null, key: string): boolean {
  const row = product?.catalog.models.find((candidate) => candidate.key === key);
  const named = row === undefined ? null : readerNamed(row.fields);
  return named !== null && product !== null && inside(named, product.paths.models);
}

/** The action the dialog sends: files only go when the box is on and there is something to offer. `args` as in `deletableFile`. */
export function removeAction(item: ModelItem, deleteFiles: boolean, args: readonly unknown[] = []): ProductAction {
  return { action: 'remove_model', key: item.key, delete_artifact: deleteFiles && (deletableFile(item) !== null || leavesPrepared(item, args)) };
}
