// The "Recent" card: the daemon's event log reduced to what a person wants on the start page. Every
// kind has its words and its icon in `app/eventWords.ts`, the same table the events card of Activity
// reads, so the same event reads the same in both places — the memory check's figures included,
// which both cards word with the preflight modal's sentence. A kind of a newer daemon, which this
// build has no words for, is shown only when it is a warning or an error, in the daemon's own
// message, so that nothing important is hidden and the noisy bookkeeping kinds never flood the card.
import type { Dashboard, DaemonEvents } from '../../api';
import { listedForPerson, titleOf, wordsOf, type EventIcon } from '../../app/eventWords';
import type { I18n } from '../../i18n';
import { bodyOf } from '../preflight/words';

export interface RecentItem {
  readonly id: number;
  readonly glyph: EventIcon;
  readonly title: string;
  readonly detail: string | null;
  /** Milliseconds between the event and `nowMs`. */
  readonly ageMs: number;
}

type Event = DaemonEvents['events'][number];

/** How many rows the card shows. */
export const RECENT_ROWS = 4;

function modelName(dashboard: Dashboard, key: string | null): string {
  if (key === null || key === '') return '';
  const row = dashboard.models.models.find((candidate) => candidate.key === key);
  return row === undefined || row.display_name === '' ? key : row.display_name;
}

/**
 * The word beside the title. The memory check is the one row the window words from numbers: the
 * figures the event carries, in the preflight modal's sentence and the window's language. Every
 * other row is the daemon's own — its sentence of an event it called a problem, or how long it
 * took — and a warning of a daemon that wrote no figures is that too.
 */
function detailOf(event: Event, known: NonNullable<ReturnType<typeof wordsOf>>, loud: boolean, dashboard: Dashboard, i18n: I18n): string | null {
  const facts = event.kind === 'preflight_warning' ? event.preflight_facts ?? null : null;
  if (facts !== null) return bodyOf(i18n, facts, modelName(dashboard, facts.model));
  const duration = event.duration_ms;
  if (duration === null || duration <= 0) return loud && known.icon === 'warn' && known.quiet !== true ? event.message : null;
  return known.duration === undefined ? null : i18n.t(known.duration, { time: i18n.format.durationExact(duration) });
}

function itemOf(event: Event, dashboard: Dashboard, nowMs: number, i18n: I18n): RecentItem | null {
  const ageMs = Math.max(0, nowMs - event.timestamp_ms);
  const severity = event.severity === 'error' ? 'error' : event.severity === 'warn' ? 'warn' : 'info';
  const known = wordsOf(event.kind);
  const loud = severity === 'warn' || severity === 'error';
  if (known !== undefined) {
    // A problem wears the warning or the error icon, whatever the kind; the rest follows the kind's meaning.
    const glyph: EventIcon = severity === 'error' ? 'error' : severity === 'warn' ? 'warn' : known.icon;
    return { id: event.id, glyph, title: titleOf(known, i18n, modelName(dashboard, event.model)), detail: detailOf(event, known, loud, dashboard, i18n), ageMs };
  }
  // What the daemon says only of itself is listed here only when it says it is a problem, in its own words.
  if (!listedForPerson(event.kind, severity) || !loud || event.message === '') return null;
  return { id: event.id, glyph: severity === 'error' ? 'error' : 'warn', title: event.message, detail: null, ageMs };
}

/** The newest rows first. `nowMs` is the daemon's own clock at the sample, so ages never drift. */
export function recentEvents(dashboard: Dashboard, nowMs: number, i18n: I18n): readonly RecentItem[] {
  const events = [...(dashboard.events?.events ?? [])].sort((a, b) => b.timestamp_ms - a.timestamp_ms || b.id - a.id);
  return events.flatMap((event) => itemOf(event, dashboard, nowMs, i18n) ?? []).slice(0, RECENT_ROWS);
}
