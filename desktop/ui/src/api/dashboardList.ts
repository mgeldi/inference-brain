// The model list is 98 % of a dashboard and moves only when the daemon's `models_revision` does, so
// the shell leaves it out of an event for as long as the page holds the list of that revision
// (`desktop/src-tauri/src/sent.rs`). This is the page's half: put the list it holds back into an
// event that has none, and say when it holds none for the revision the event names, which is the
// moment to ask the shell for the whole document (`IbApi.dashboard`, `createStore`).
//
// A list is the page's for a revision when the dashboard it holds states that revision: every
// document the page keeps has the list its `models_revision` names (a whole event carries both, and
// an event without a list is only ever completed with a list of its own revision). Nothing here
// reads the rows.
import type { Dashboard, DashboardUpdate } from './types';

/** Whether an event carries its model list. */
function isWhole(update: DashboardUpdate): update is Dashboard {
  return update.models !== undefined;
}

/**
 * The dashboard `update` says, with the list `held` has put into it when `update` carries none:
 * `update` itself when it is whole, and `null` when it has no list and `held` has none for the
 * revision it names (no dashboard yet, another revision, or no revision to compare). An update
 * that is not complete is never applied half: the page keeps the document it has until it reads
 * the whole one.
 */
export function completed(held: Dashboard | null, update: DashboardUpdate): Dashboard | null {
  if (isWhole(update)) return update;
  if (held === null || update.models_revision === null || update.models_revision !== held.models_revision) return null;
  return { ...update, models: held.models };
}
