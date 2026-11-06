// The events card's rows: every event of the daemon's log, newest first, in the window's words. A
// kind has words and an icon of its own in `app/eventWords.ts` (the same table the start page's
// "Recent" card reads); a kind of a newer daemon, which this build has no words for, is shown in the
// daemon's own message, so nothing is hidden. The one row whose words the window writes from
// numbers is the memory check: the event carries the figures its sentence was written from
// (`preflight_facts`), and the row says them with the preflight modal's sentence, in the window's
// own language. What the daemon says only of itself — a readiness marker, the scope a process was
// placed in, the per-request bookkeeping of the port — is not listed as an event at all: it stays in
// the logs, and shows up in the window only when the daemon reports it as a warning or an error. The
// filter keeps warnings, or errors, or everything.
import type { Dashboard } from '../../api';
import { listedForPerson, titleOf, wordsOf, type EventIcon } from '../../app/eventWords';
import type { PreflightFacts } from '../../api/preflight';
import type { I18n } from '../../i18n';
import { bodyOf } from '../preflight/words';

export type EventFilter = 'all' | 'warn' | 'error';
export type Severity = 'info' | 'warn' | 'error';

export interface EventRow {
  readonly id: number;
  readonly atMs: number;
  readonly severity: Severity;
  readonly glyph: EventIcon;
  readonly title: string;
  readonly detail: string | null;
  /** A model that stopped on its own: the one row of this list a person can ask why about. */
  readonly crash: boolean;
}

/** The severity word of the daemon (`info`, `warn`, `error`); any other word reads as `info`. */
export function severityOf(word: string): Severity {
  return word === 'warn' || word === 'error' ? word : 'info';
}

type Event = NonNullable<Dashboard['events']>['events'][number];

function modelName(dashboard: Dashboard, key: string | null): string {
  if (key === null || key === '') return '';
  const row = dashboard.models.models.find((candidate) => candidate.key === key);
  return row === undefined || row.display_name === '' ? key : row.display_name;
}

/**
 * The memory check's figures, as the event carries them. `null` for every other kind, and for a
 * warning of a daemon that wrote none: that row keeps the daemon's sentence, as it always did.
 */
function factsOf(event: Event): PreflightFacts | null {
  return event.kind === 'preflight_warning' ? event.preflight_facts ?? null : null;
}

/**
 * The line under the title that is the daemon's own. Its sentence says what the window's words
 * cannot (why it was a warning, what failed), and only where the daemon itself called it a warning
 * or an error: an info line of it is for the logs. A duration says how long the event took.
 */
function daemonDetail(event: Event, known: ReturnType<typeof wordsOf>, loud: boolean, title: string, i18n: I18n): string | null {
  const duration = event.duration_ms;
  if (known !== undefined && loud && known.quiet !== true && event.message !== '' && event.message !== title) return event.message;
  return known?.duration !== undefined && duration !== null && duration > 0
    ? i18n.t(known.duration, { time: i18n.format.durationExact(duration) })
    : null;
}

/** The row of one event, or `null` for what the daemon says only of itself. */
function rowOf(event: Event, dashboard: Dashboard, i18n: I18n): EventRow | null {
  const severity = severityOf(event.severity);
  const loud = severity !== 'info';
  if (!listedForPerson(event.kind, severity)) return null;
  const known = wordsOf(event.kind);
  // A problem wears the warning or the error icon, whatever the kind; the rest follows the kind's meaning.
  const glyph: EventIcon = severity === 'error' ? 'error' : severity === 'warn' ? 'warn' : (known?.icon ?? 'info');
  const title = known === undefined ? event.message : titleOf(known, i18n, modelName(dashboard, event.model));
  // The memory check's figures are the window's sentence of the same finding, in the language of
  // the window: what the modal says of them, with the model the finding names.
  const facts = factsOf(event);
  const detail = facts === null ? daemonDetail(event, known, loud, title, i18n) : bodyOf(i18n, facts, modelName(dashboard, facts.model));
  return { id: event.id, atMs: event.timestamp_ms, severity, glyph, title, detail, crash: event.kind === 'model_exited_unexpected' };
}

/** Every event a person is shown, newest first. */
export function eventRows(dashboard: Dashboard, i18n: I18n): readonly EventRow[] {
  const events = [...(dashboard.events?.events ?? [])].sort((a, b) => b.timestamp_ms - a.timestamp_ms || b.id - a.id);
  return events.flatMap((event) => rowOf(event, dashboard, i18n) ?? []);
}

/** The rows a filter lets through. */
export function filterEvents(rows: readonly EventRow[], filter: EventFilter): readonly EventRow[] {
  return filter === 'all' ? rows : rows.filter((row) => row.severity === filter);
}
