// A folder's path in one line of a row: the last part names the folder and the first says which
// machine and which root it hangs under, so a long path is cut **in the middle** — the start and
// the end stay readable. The row carries the whole path as its tooltip; nothing here invents a
// path, it only shortens one the shell resolved.
import { ELLIPSIS } from './symbols';

/** A Windows path's home folder (`C:\Users\<name>`), the part of it that names the person. */
const WINDOWS_HOME = /^[A-Za-z]:[\\/]Users[\\/][^\\/]+(?=[\\/]|$)/i;
/** A Unix home folder (`/home/<name>`, `/Users/<name>`). */
const UNIX_HOME = /^\/(?:home|Users)\/[^/]+(?=\/|$)/;

/**
 * A path as the window shows it: in the form of its system, one kind of separator (a Windows path
 * the library joined as `…\python/python.exe` reads `…\python\python.exe`), and with the home folder
 * abbreviated, so that no user name stands on a screen (`%USERPROFILE%\…` on Windows, `~/…`
 * elsewhere). Shown only: what is copied stays the path as it is.
 */
export function shownPath(path: string): string {
  if (/^[A-Za-z]:[\\/]/.test(path)) return path.replaceAll('/', '\\').replace(WINDOWS_HOME, '%USERPROFILE%');
  return path.replace(UNIX_HOME, '~');
}

/** How many characters stand at each end of a middle-cut path. */
const EDGE = 18;

/**
 * `path` with its middle cut out, when it does not fit: `the start…the end`. A path of
 * `2 * edge + 1` characters or fewer is returned as it is, so a short path is never marked as long.
 */
export function middleTruncate(path: string, edge = EDGE): string {
  if (edge <= 0 || path.length <= edge * 2 + 1) return path;
  return `${path.slice(0, edge)}${ELLIPSIS}${path.slice(-edge)}`;
}
