// The configuration check of Settings → Diagnostics, as data. The product service runs the library's own
// doctor and keeps the report in its snapshot (`doctor`); a report that finds something is also a failed
// job, whose error is the doctor's output. This file reads that pair: which report an ended job produced,
// and the rows it is drawn as — the strict check's rows the report carries as data, each with the
// reason's stable code (PL1), and, for a report of an older shell, the verdict's text read as one row
// per model. Pure, so that a test can read the rows without drawing them; the words of a code are
// `reasonWords.ts`.
import type { ProductAction, ProductSnapshot } from '../../api/types';
import type { Outcome } from './useAction';

/** The doctor's report as the product snapshot carries it. */
export type DoctorReport = NonNullable<ProductSnapshot['doctor']>;

/** `Preflight` of the product service: the default configuration, or every model strictly. */
export function checkAction(strict: boolean): ProductAction {
  return { action: 'preflight', model: null, strict };
}

/**
 * The report a check produced, or `null` when it produced none. A passed check is a job that
 * succeeded. A check that found something fails its job with the doctor's output and has stored the
 * report first, so the job's words are the report's output. A job that failed in any other way (the
 * call was refused, the catalog could not be read) left the report that was there before, which is not
 * this check's answer.
 */
export function reportAfter(outcome: Outcome, doctor: DoctorReport | null): DoctorReport | null {
  if (doctor === null) return null;
  if (outcome.ok) return doctor;
  return !doctor.valid && outcome.message !== null && outcome.message.trim() === doctor.output.trim() ? doctor : null;
}

export type CheckStatus = 'pass' | 'fix';

/** One line of the report: the doctor's `PASS` or `FIX`, the name of what it checked, and its own words. */
export interface CheckRow {
  readonly status: CheckStatus;
  readonly name: string;
  readonly detail: string;
}

export function rowsOf(report: DoctorReport): readonly CheckRow[] {
  return report.checks.map((check) => ({ status: check.passed ? 'pass' : 'fix', name: check.name, detail: check.detail.trim() }));
}

/**
 * What the doctor printed beyond its lines: its output, when no line already says it. The service's
 * report is one line whose detail is the whole output, so that is shown once.
 */
export function extraOf(report: DoctorReport): string {
  const output = report.output.trim();
  return report.checks.some((check) => check.detail.trim() === output) ? '' : output;
}

/**
 * One model the strict check found a fault in: the key the doctor names it by, the reason (the
 * window's own words for a code it knows, the check's sentence for one it does not), the path the
 * reason names (a program that is not there, a file that cannot be read), when it names one, and
 * the reason's stable code when the report carries one.
 */
export interface ModelIssue {
  readonly model: string;
  readonly reason: string;
  readonly path: string | null;
  /** The reason as a stable word (`PreflightIssue` of the shell), absent for a row read from the text. */
  readonly code?: string;
}

/**
 * Whether the card of a model the strict check names can go to the archive (D2): the row is in the
 * catalog, is not archived already, and **its file is not on this PC** — the state the diagnosis is
 * about, and the only one `ArchiveModels` accepts. A row whose engine is missing has its file, so a
 * bulk archive of it would delete weights: that row keeps the card's own dialog of one archive, and
 * the diagnostics says nothing about it.
 */
export function archivableIssue(row: { readonly availability: string; readonly artifact_available: boolean } | null | undefined): boolean {
  return row !== null && row !== undefined && row.availability !== 'archived' && !row.artifact_available;
}

/** The words a strict check's whole answer begins with (`doctor::DoctorError::Validation`). */
const VALIDATION_FAILED = 'error: doctor validation failed: ';
/** One model's failure, as the verdict joins them: `<key>: model \`<key>\` <reason>`. */
const ISSUE = /^([^\s:]+):\s*model\s+`([^`]+)`\s+(.+)$/;

/**
 * The strict check's text as one row per model, when it has that shape: the failures of the
 * doctor's verdict are joined by `; ` and each names one model (`src/doctor.rs`, `ModelFailure`).
 * Any other text — the plain check's lines, a catalog that does not parse, a report of one line —
 * answers `[]`, and the screen shows the text as it always did.
 */
export function modelIssues(report: DoctorReport): readonly ModelIssue[] {
  const output = report.output.trim();
  if (!output.startsWith(VALIDATION_FAILED)) return [];
  return output
    .slice(VALIDATION_FAILED.length)
    .split('; ')
    .flatMap((piece) => issueOf(piece));
}

/** One joined piece as a row; nothing when the piece is not of the shape of a model's failure. */
function issueOf(piece: string): readonly ModelIssue[] {
  const found = ISSUE.exec(piece);
  const key = found?.[1];
  const model = found?.[2];
  const rest = found?.[3];
  if (key === undefined || model === undefined || rest === undefined || model.trim() === '') return [];
  // The path is what stands after the last colon of the reason: a Windows drive (`C:\…`) holds a
  // colon without a space, so the reason and its path are cut where the sentence turns to the path.
  const cut = rest.lastIndexOf(': ');
  const reason = (cut < 0 ? rest : rest.slice(0, cut)).trim();
  const path = (cut < 0 ? '' : rest.slice(cut + 2)).trim();
  return [{ model: key.trim() === '' ? model : key.trim(), reason, path: path === '' ? null : path }];
}

/**
 * The rows of the strict check (PL1): the report's own rows when it carries them — each with the
 * reason's stable code, so that a German page words it in German — and otherwise the verdict's text
 * read as one row per model. A row read from the text has no code, so the page shows the check's
 * sentence behind a lead.
 */
export function issuesOf(report: DoctorReport): readonly ModelIssue[] {
  if (report.issues.length === 0) return modelIssues(report);
  return report.issues.map((issue) => ({ model: issue.model, reason: issue.text, path: issue.path, code: issue.code }));
}

/**
 * The last check this window ran. The report itself stays in the product snapshot, but it has no time and
 * may be one an earlier window asked for, so the page shows it only after the person has pressed a button
 * here; leaving Settings and coming back keeps it, a restart of the window does not.
 */
export interface Remembered {
  readonly at: number;
  readonly strict: boolean;
}

let remembered: Remembered | null = null;

export function lastCheck(): Remembered | null {
  return remembered;
}

export function rememberCheck(check: Remembered): void {
  remembered = check;
}
