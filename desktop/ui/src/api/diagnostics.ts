// The wire shape of the diagnostic package (T-05D): the action that writes it, the answer its job
// ends with, and the `manifest.json` the archive carries. The Rust half of each is named beside it —
// `ProductAction::ExportDiagnostics` of `src/product/types.rs`, carried out by
// `src/product/service/diagnostics.rs`, whose manifest is the document of the last schema here.
//
// The default package is typed data only: the versions and platform of the build that wrote it, the
// daemon's status, the model rows **through the public allowlist**, the doctor report, the gateway as
// it stands (the mode of its guard, never a token), the hardware inventory and the configuration
// through an allow-list of keys. Two parts are an explicit choice, because they hold text nobody typed
// into a typed field: the tail of the log files and the control call history.
//
// Two rules make this file small, and the window has to keep neither of them by itself: the logs and
// the history are off by default (`LOGS_BY_DEFAULT`, `REQUEST_HISTORY_BY_DEFAULT`), and what leaves
// the machine is redacted in Rust on a best-effort basis (`DIAGNOSTICS_NOTICE`: known secret names and
// shapes, never a promise that nothing secret is left). The window says what to include and where to
// write; it never redacts, never sends a value it believes sensitive, never sees the archive's
// contents, and never says "secrets are removed" in its own words.
//
// The reader is tolerant the way `schemas.ts` is, and repeats its private helpers (`text`, `flag`,
// `list`) because that file keeps them private: a key that is missing, or `null` where the Rust type
// has no `Option`, reads as its default; a key this build does not know is ignored.
import { z } from 'zod';

import type { ProductAction } from './types';

const text = z
  .string()
  .nullish()
  .transform((value) => value ?? '');
const flag = z
  .boolean()
  .nullish()
  .transform((value) => value ?? false);

/** A `Vec<T>`: absent and `null` read as the empty list. */
function list<T extends z.ZodType>(item: T) {
  return z
    .array(item)
    .nullish()
    .transform((value) => value ?? []);
}

/** A `usize` of the Rust side: absent and `null` read as `0`. */
function count(schema: z.ZodNumber) {
  return schema
    .nullish()
    .transform((value) => value ?? 0);
}

/**
 * The request history is off until the person says otherwise: the calls the daemon answered are the
 * one part of the package a person can least afford to hand out.
 */
export const REQUEST_HISTORY_BY_DEFAULT = false;

/**
 * The log files are off until the person says otherwise: a backend prints what it likes, and a
 * scrubber cannot know every word. The control says "may contain secrets, review before sharing".
 */
export const LOGS_BY_DEFAULT = false;

/**
 * What the package and the job's message say about the redaction, and what a screen that offers the
 * export says beside it. It is the Rust side's sentence (`NOTICE` of `diagnostics.rs`); a test holds
 * the two together.
 */
export const DIAGNOSTICS_NOTICE =
  'Redacted on a best-effort basis: known secret names and shapes were removed, nothing more. Review the package before you share it';

/**
 * The `result` of an `export_diagnostics` job, as `diagnostics.rs` writes it: where the archive went,
 * the files it holds in the order it holds them, their size, and whether the history and the logs
 * were asked for. `destination` is the path the person chose; the export refused a file that was
 * already there and a path that does not end in `.zip`.
 */
export const DiagnosticsResultSchema = z.object({
  destination: text,
  entries: list(z.string()),
  bytes: count(z.number().int().nonnegative()),
  request_history: flag,
  logs: flag,
});

/**
 * `manifest.json` of the archive: the layout version, what the package holds, the notice that the
 * redaction is a best effort, what the scrubber looks for (`redacted`) and what it does not cover
 * (`not_covered`). A screen shows these as they are written there; they are the export's own words,
 * not the window's, so the two cannot disagree about what left the machine.
 */
export const DiagnosticsManifestSchema = z.object({
  package: text,
  schema: count(z.number().int().positive()),
  request_history: flag,
  logs: flag,
  entries: list(z.string()),
  notice: text,
  redacted: list(z.string()),
  not_covered: list(z.string()),
});

export type DiagnosticsResult = z.output<typeof DiagnosticsResultSchema>;
export type DiagnosticsManifest = z.output<typeof DiagnosticsManifestSchema>;

/** What the person adds to the default package. Both are off unless the person chose them. */
export interface DiagnosticsChoices {
  readonly requestHistory?: boolean;
  readonly logs?: boolean;
}

/**
 * The action of `export_diagnostics`: one archive at `destination` (a `.zip` path chosen in the save
 * dialog, in a folder that exists), the control call history and the log tail inside it only when the
 * person asked for them. The export writes it atomically with mode 0600 and never over a file that is
 * there.
 */
export function exportDiagnosticsAction(
  destination: string,
  choices: DiagnosticsChoices = {},
): ProductAction {
  return {
    action: 'export_diagnostics',
    destination,
    include_request_history: choices.requestHistory ?? REQUEST_HISTORY_BY_DEFAULT,
    include_logs: choices.logs ?? LOGS_BY_DEFAULT,
  };
}
