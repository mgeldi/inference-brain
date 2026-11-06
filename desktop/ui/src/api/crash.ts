// What the window reads of a crash: the folder the daemon named when a model stopped by itself
// (`status.last_crash_log_dir`) and the few lines of the backend's standard error that look like
// trouble. The shell answers it with `crash_summary`, which reads only a folder of the product's own
// log directory, only `raw-logs.json`, only as a regular file of at most two megabytes, and answers at
// most twenty lines (`src/desktop/crash.rs` in the library). Read once, here, at the edge: the
// document of the shell is `path` and `lines`, and a page over a shell that cannot read a crash folder
// has no `crash` member at all and then offers no reason — which the window words, and never guesses.
import { z } from 'zod';

/** One crash folder: where it is, and the lines of the backend that speak of the stop. */
export interface CrashSummary {
  /** The crash folder, as the daemon named it. */
  readonly path: string;
  /** The lines, oldest first: the last of the backend's standard error that look like an error or a warning. */
  readonly lines: readonly string[];
}

/**
 * The shell's answer, read tolerantly: a document with no `path`, or a `path` of nothing, is no path,
 * and a `lines` that is not a list is no lines, as is a list whose items are not text. A reply that is
 * not a document at all is refused by the caller, as every unreadable reply is.
 */
export const CrashSummarySchema = z
  .object({ path: z.string().nullish(), lines: z.unknown().optional() })
  .transform((answer) => ({
    path: answer.path ?? '',
    lines: Array.isArray(answer.lines)
      ? answer.lines.filter((line): line is string => typeof line === 'string' && line !== '')
      : [],
  }));

export interface CrashApi {
  /** The lines of the crash folder `path`, oldest first. Refused in words for a folder this shell will not read. */
  summary(path: string): Promise<CrashSummary>;
}
