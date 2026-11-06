// Moving every model of one build onto another (EN5): the decisions the Engines screen makes around
// `move_models`, with no React in them. Which build the models go to when a removal is refused because
// models run on it, which builds a card may take models from, what the job's `result` says (`moved`,
// `kept`, `running`, or the `error_code` of a move where no row could go), and the flow of "move, then
// remove" with the one rule that matters: a row that stays means the build is **not** removed.
import { z } from 'zod';

import type { ProductAction } from '../../api';
import type { I18n, MessageKey } from '../../i18n';
import type { Outcome } from './jobs';
import type { Build } from './model';
import { engineTitle } from './words';

/** `ProductAction::MoveModels` for the models of `from` onto `to`. */
export function moveAction(from: Build, to: Build): ProductAction {
  return { action: 'move_models', from: from.runtime.id, to: to.runtime.id };
}

/** Another registered build of the same backend kind as `build` that works: `candidates` minus `build` and the broken. */
function siblings(build: Build, candidates: readonly Build[]): readonly Build[] {
  return candidates.filter((other) => other.runtime.id !== build.runtime.id && other.runtime.backend === build.runtime.backend && other.status !== 'broken');
}

/**
 * The build the models of `build` go to when its removal is refused because models run on it: another
 * build of the **same backend kind** (a model keeps the engine it was made for), one that works, a
 * managed one first (the one Inference Brain looks after), else the first. `null` when there is none.
 */
export function moveTarget(build: Build, builds: readonly Build[]): Build | null {
  const others = siblings(build, builds);
  return others.find((other) => other.runtime.ownership === 'managed') ?? others[0] ?? null;
}

/**
 * The builds whose models `build` can take over, for the card's action: other builds of its kind with
 * models on them — one whose program is gone too, which is the build whose models most need a new
 * place. A build that does not work takes none.
 */
export function moveSources(build: Build, builds: readonly Build[]): readonly Build[] {
  if (build.status === 'broken') return [];
  return builds.filter((other) => other.runtime.id !== build.runtime.id && other.runtime.backend === build.runtime.backend && other.models > 0);
}

/** The two names a move is worded with: the engine as the window calls it, told apart by version where the names are the same. */
export function moveNames(from: Build, to: Build, family: string, i18n: I18n): { readonly source: string; readonly target: string } {
  const source = engineTitle(from.runtime, family, i18n);
  const target = engineTitle(to.runtime, family, i18n);
  if (source.toLowerCase() !== target.toLowerCase()) return { source, target };
  const versioned = (build: Build, title: string): string => (build.runtime.version === '' ? title : `${title} ${build.runtime.version}`);
  return { source: versioned(from, source), target: versioned(to, target) };
}

// --- what the job says --------------------------------------------------------------------------------

const Result = z.object({
  error_code: z.string().optional(),
  moved: z.array(z.string()).optional(),
  kept: z.array(z.object({ model: z.string(), code: z.string() })).optional(),
  running: z.array(z.string()).optional(),
});

/** A row that stays where it is, and the code the service gives for it. */
export interface KeptRow {
  readonly model: string;
  readonly code: string;
}

export type MoveReport =
  /** The move went through: the rows that moved, the rows that stayed (none, when everything went), the rows that run now. */
  | { readonly kind: 'moved'; readonly moved: readonly string[]; readonly kept: readonly KeptRow[]; readonly running: readonly string[] }
  /** No row could move: all of them stay (`models_kept`). Nothing was changed. */
  | { readonly kind: 'stayed'; readonly kept: readonly KeptRow[] }
  /** Nothing runs on the build any more (`no_models`): there is nothing to move. */
  | { readonly kind: 'nothing' }
  /** Any other failure; the service's own words. */
  | { readonly kind: 'failed'; readonly words: string };

/** What the finished job of a `move_models` says, by the code the service gave it. */
export function moveReport(outcome: Outcome): MoveReport {
  const parsed = Result.safeParse(outcome.job?.result);
  const result = parsed.success ? parsed.data : {};
  if (outcome.ok) return { kind: 'moved', moved: result.moved ?? [], kept: result.kept ?? [], running: result.running ?? [] };
  if (result.error_code === 'models_kept') return { kind: 'stayed', kept: result.kept ?? [] };
  if (result.error_code === 'no_models') return { kind: 'nothing' };
  return { kind: 'failed', words: outcome.words };
}

/** How a move followed by the removal came to its end. */
export type MoveRemoval =
  /** Every model moved (`moved` of them) and the build was removed. */
  | { readonly kind: 'removed'; readonly moved: number }
  /** Some or all rows stay (`moved` went): the build was **not** removed, models still run on it. */
  | { readonly kind: 'stay'; readonly moved: number; readonly kept: readonly KeptRow[] }
  | { readonly kind: 'move-failed'; readonly words: string }
  /** The models moved and the removal was refused all the same (the service's word is in `outcome`). */
  | { readonly kind: 'remove-failed'; readonly moved: number; readonly outcome: Outcome };

/**
 * Moves the models, then removes the build, and stops between the two when a row stays: the removal of
 * an engine models still run on would only be refused again, and the person is told which rows stay.
 */
export async function moveThenRemove(move: () => Promise<Outcome>, remove: () => Promise<Outcome>): Promise<MoveRemoval> {
  const report = moveReport(await move());
  if (report.kind === 'failed') return { kind: 'move-failed', words: report.words };
  if (report.kind === 'stayed') return { kind: 'stay', moved: 0, kept: report.kept };
  if (report.kind === 'moved' && report.kept.length > 0) return { kind: 'stay', moved: report.moved.length, kept: report.kept };
  const moved = report.kind === 'moved' ? report.moved.length : 0;
  const outcome = await remove();
  return outcome.ok ? { kind: 'removed', moved } : { kind: 'remove-failed', moved, outcome };
}

// --- the words ----------------------------------------------------------------------------------------

const REASONS = {
  cannot_read: 'engines.move.reason.cannot_read',
  shadowed: 'engines.move.reason.shadowed',
} as const satisfies Record<string, MessageKey>;

function isReason(code: string): code is keyof typeof REASONS {
  return Object.hasOwn(REASONS, code);
}

/** A kept row as it is listed: the name a person knows the model by, and why it stays. */
export interface KeptLine {
  readonly name: string;
  readonly reason: string;
}

/**
 * The rows that stay, in the window's language: each by the name the Models screen shows (the key where the
 * window knows none), with the reason its code stands for; a code this build has no words for says only that
 * the row stays.
 */
export function keptLines(kept: readonly KeptRow[], i18n: I18n, modelNames: ReadonlyMap<string, string>): readonly KeptLine[] {
  return kept.map((row) => ({
    name: modelNames.get(row.model) ?? row.model,
    reason: i18n.t(isReason(row.code) ? REASONS[row.code] : 'engines.move.reason.other'),
  }));
}

/** How the sentence above the list reads: a warning while some rows went, an error when none could. */
export function stayTone(moved: number): 'warn' | 'error' {
  return moved === 0 ? 'error' : 'warn';
}

/** The sentence above the list of rows that stay: how many went (if any) and where. */
export function stayLead(i18n: I18n, moved: number, target: string): string {
  return moved === 0 ? i18n.t('engines.move.noneMoved', { target }) : i18n.tn('engines.move.partMoved', moved, { target });
}
