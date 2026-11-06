// Taking a model out of the list: whether a row may be removed, and whether its file can go with it.
// Pure: the row says what it is, this says what the menu and the dialog offer. The product service
// removes the entry from the catalog and, when asked, the file the entry names; it does not look at
// the daemon, so the window holds back a model the daemon has loaded.
import type { ProductAction } from '../../api';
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
  readonly bytes: number | null;
}

/**
 * The file that goes with the entry when the person asks for it, or `null` when there is none to
 * offer. The service deletes the file the catalog row names, and refuses the whole removal when
 * that file is not there: a row whose weights are not on this PC offers nothing.
 */
export function deletableFile(item: ModelItem): ModelFile | null {
  const { row } = item;
  if (!row.artifact_available || row.file === '') return null;
  return { bytes: item.fit.sizeBytes ?? row.artifact_bytes ?? null };
}

/** The action the dialog sends: the file only goes when the box is on and there is a file to offer. */
export function removeAction(item: ModelItem, deleteFile: boolean): ProductAction {
  return { action: 'remove_model', key: item.key, delete_artifact: deleteFile && deletableFile(item) !== null };
}
