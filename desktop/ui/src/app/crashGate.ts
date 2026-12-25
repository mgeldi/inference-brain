// The one place a surface asks whether this window can read a crash folder, and which model that
// crash is about. The dialog is one for the window and is opened through the store, so the toast,
// the start page and Activity all ask here and all open the same dialog. Pure: it reads the two
// members the shell offers (`api.crash`, `api.shell.openCrashFolder`) and the folder the daemon
// named (`status.last_crash_log_dir`), and nothing else.
import type { Dashboard, IbApi } from '../api';
import type { CrashApi, CrashSummary } from '../api/crash';
import { contextShortOf, contextThatFits } from '../lib/contextShort';

export type { CrashSummary };

/** The reader of crash folders: the `crash` member of a shell that has one (`src/api/crash.ts`). */
export type CrashReader = CrashApi;

/** What this window can do about the last crash: read its lines, and maybe open its folder. */
export interface CrashAccess {
  /** The crash folder the daemon named. */
  readonly path: string;
  readonly read: CrashReader;
  /** Opens the folder in the file manager, or `null` for a shell that cannot. */
  readonly open: ((path: string) => Promise<void>) | null;
}

/** The crash reader of `api`: the member of a shell that reads crash folders, `null` for one that has none. */
function readerOf(api: IbApi): CrashReader | null {
  return api.crash ?? null;
}

/** The shell's "open the crash folder", read beside `openLogs`; `null` for a shell that has none. */
function openerOf(api: IbApi): ((path: string) => Promise<void>) | null {
  const shell = api.shell;
  if (typeof shell.openCrashFolder !== 'function') return null;
  return (path: string) => shell.openCrashFolder(path);
}

/** The last crash this window can read: its folder, its reader and the way to its folder — or `null` when there is nothing to read. */
export function crashAccessOf(dashboard: Pick<Dashboard, 'status'> | null, api: IbApi): CrashAccess | null {
  const path = dashboard?.status.last_crash_log_dir ?? '';
  const read = readerOf(api);
  if (path === '' || read === null) return null;
  return { path, read, open: openerOf(api) };
}

/**
 * The smaller memory to offer for the crash folder `path`: only for the last crash, when its engine
 * said the memory has no room and the catalog still asks for the memory it refused.
 */
export function crashFixOf(
  dashboard: Pick<Dashboard, 'status' | 'models'> | null,
  path: string,
): { readonly model: string; readonly tokens: number } | null {
  const short = dashboard === null ? null : contextShortOf(dashboard.status);
  if (short === null || dashboard?.status.last_crash_log_dir !== path) return null;
  if (dashboard.models.models.find((row) => row.key === short.model)?.context !== short.tokens) return null;
  const tokens = contextThatFits(short);
  return tokens === null ? null : { model: short.model, tokens };
}

/** The model a crash is about, by the name the catalog gives it (its key where it has none), or `null` when the daemon named no model. */
export function crashModelNameOf(dashboard: Pick<Dashboard, 'status' | 'models'> | null): string | null {
  if (dashboard === null) return null;
  const key = dashboard.status.recovery?.failed_model ?? dashboard.status.model ?? '';
  if (key === '') return null;
  const shown = dashboard.models.models.find((row) => row.key === key)?.display_name ?? '';
  return shown === '' ? key : shown;
}
