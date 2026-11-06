// A folder's path in one line of a row: the last part names the folder and the first says which
// machine and which root it hangs under, so a long path is cut **in the middle** — the start and
// the end stay readable. The row carries the whole path as its tooltip; nothing here invents a
// path, it only shortens one the shell resolved.
import { ELLIPSIS } from './symbols';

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
