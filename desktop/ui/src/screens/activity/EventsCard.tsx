// The events card: what the daemon's log says happened, newest first, with a filter for warnings and
// errors. A short list opens first; the whole list is one click away. Each row keeps its time and,
// when the day is not today, the day.
import { useState } from 'react';

import { EventMark } from '../../components/state/EventMark';
import { Button } from '../../components/ui/Button';
import { Card, CardHeader } from '../../components/ui/Card';
import { SegmentedControl } from '../../components/ui/SegmentedControl';
import { useI18n } from '../../i18n/react';
import { filterEvents, type EventFilter, type EventRow } from './events';
import { whenOf } from './time';

/** How many events show before "Show all". */
const SHOWN = 8;

interface EventsCardProps {
  readonly rows: readonly EventRow[];
  readonly nowMs: number;
  /**
   * Opens the window's crash dialog, for the rows of a model that stopped on its own. `null` or absent
   * where the window has no crash folder to read — the same question the toast and the start page ask.
   */
  readonly onWhy?: (() => void) | null;
}

/** The card. */
export function EventsCard({ rows, nowMs, onWhy }: EventsCardProps) {
  const i18n = useI18n();
  const { t, tn } = i18n;
  const [filter, setFilter] = useState<EventFilter>('all');
  const [all, setAll] = useState(false);
  const shown = filterEvents(rows, filter);
  const visible = all ? shown : shown.slice(0, SHOWN);
  return (
    <Card aria-labelledby="activity-events" className="overflow-hidden">
      <CardHeader
        level={2}
        title={<span id="activity-events">{t('activity.events.title')}</span>}
        meta={
          <SegmentedControl
            size="sm"
            label={t('activity.events.filter')}
            value={filter}
            onValueChange={setFilter}
            options={[
              { value: 'all', label: t('activity.events.all') },
              { value: 'warn', label: t('activity.events.warnings') },
              { value: 'error', label: t('activity.events.errors') },
            ]}
          />
        }
      />
      {visible.length === 0 ? (
        <p className="m-0 p-4 text-fg-3" data-events-empty>
          {t(rows.length === 0 ? 'activity.events.none' : filter === 'warn' ? 'activity.events.noWarnings' : 'activity.events.noErrors')}
        </p>
      ) : (
        <ul className="m-0 list-none p-0">
          {visible.map((row) => (
            <li
              key={row.id}
              data-event={row.severity}
              data-event-icon={row.glyph}
              className="grid grid-cols-[16px_minmax(0,1fr)_auto] items-start gap-2.5 border-t border-line px-4 py-2.5 first:border-t-0"
            >
              <EventMark icon={row.glyph} />
              <div className="min-w-0">
                <div className="[overflow-wrap:anywhere]">{row.title}</div>
                {row.detail === null ? null : <div className="text-xs leading-[18px] text-fg-3 [overflow-wrap:anywhere]">{row.detail}</div>}
                {row.crash && typeof onWhy === 'function' ? (
                  <Button
                    size="sm"
                    variant="ghost"
                    className="mt-1 px-2"
                    aria-label={t('crash.whyAria', { action: t('crash.why'), model: row.title })}
                    onClick={onWhy}
                  >
                    {t('crash.why')}
                  </Button>
                ) : null}
              </div>
              <time dateTime={new Date(row.atMs).toISOString()} className="text-xs leading-5 whitespace-nowrap text-fg-3 tabular-nums">
                {whenOf(i18n, row.atMs, nowMs)}
              </time>
            </li>
          ))}
        </ul>
      )}
      {shown.length > SHOWN ? (
        <div className="border-t border-line px-3 py-1.5">
          <Button
            variant="ghost"
            size="sm"
            aria-expanded={all}
            onClick={() => {
              setAll(!all);
            }}
          >
            {all ? t('activity.events.showFewer') : tn('activity.events.showAll', shown.length)}
          </Button>
        </div>
      ) : null}
    </Card>
  );
}
