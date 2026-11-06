// The GPU-lease card: the lease that lasts (who has the card, since when, and "Take back"), then the
// leases that ended with how long each lasted and how it ended. The history is the daemon's when it
// keeps one; when it does not, the card says so instead of showing an empty list that would read as
// "no lease has ever happened".
import { Info } from 'lucide-react';
import { useState } from 'react';

import { StateGlyph } from '../../components/state/StateGlyph';
import { Button } from '../../components/ui/Button';
import { Card, CardHeader } from '../../components/ui/Card';
import { Icon } from '../../components/ui/Icon';
import { cn } from '../../lib/cn';
import { MIDDLE_DOT, SPACE } from '../../lib/symbols';
import { useI18n } from '../../i18n/react';
import { END_WORDS, type LeaseRow } from './leases';
import { shortSpan, spanOf } from './time';
import type { AfterLease } from '../../app/liveState';

/** A lease that lasts, as `status.lease.holders` reports it. */
export interface ActiveRow {
  readonly id: string;
  readonly holder: string;
  readonly pid: number;
  readonly reason: string | null;
  readonly sinceMs: number;
}

interface LeasesCardProps {
  readonly active: readonly ActiveRow[];
  /** The leases that ended; `null` when the daemon keeps no history. */
  readonly history: readonly LeaseRow[] | null;
  /** How long the card was lent today, or `null` when that cannot be told. */
  readonly lentTodayMs: number | null;
  /** The daemon's clock at the sample. */
  readonly nowMs: number;
  /** The model that loads again afterwards, when the page knows which. */
  readonly resumes: AfterLease;
  readonly pendingTakeBack: boolean;
  readonly onTakeBack: () => void;
}

function ActiveLease({ lease, nowMs, resumes, pending, onTakeBack }: { readonly lease: ActiveRow; readonly nowMs: number; readonly resumes: AfterLease; readonly pending: boolean; readonly onTakeBack: () => void }) {
  const i18n = useI18n();
  const { t, format } = i18n;
  const parts = [
    t('activity.leases.since', { time: format.clock(lease.sinceMs) }),
    format.duration(nowMs - lease.sinceMs),
    ...(lease.reason === null || lease.reason === '' ? [] : [lease.reason]),
    resumes.kind === 'none' ? t('activity.leases.afterNone') : resumes.kind === 'unnamed' ? t('activity.leases.afterAny') : t('activity.leases.after', { model: resumes.name }),
  ];
  return (
    <div data-lease-active className="grid grid-cols-[16px_minmax(0,1fr)_auto] items-start gap-x-2.5 gap-y-0.5 bg-hover px-4 py-2.5">
      <StateGlyph name="lent" className="mt-0.5" />
      <b className="min-w-0 font-medium [overflow-wrap:anywhere]">
        {lease.holder} <span className="text-xs font-normal text-fg-3 tabular-nums">{t('activity.leases.pid', { pid: lease.pid })}</span>
      </b>
      <Button variant="danger" size="sm" busy={pending} disabled={pending} onClick={onTakeBack}>
        {t('activity.leases.takeBack')}
      </Button>
      <span className="col-span-3 col-start-2 text-xs leading-[18px] text-fg-3">{parts.join(`${SPACE}${MIDDLE_DOT}${SPACE}`)}</span>
    </div>
  );
}

function EndedLease({ lease, nowMs }: { readonly lease: LeaseRow; readonly nowMs: number }) {
  const i18n = useI18n();
  const { t, dynamic, format } = i18n;
  const parts = [
    format.duration(lease.durationMs),
    dynamic(END_WORDS[lease.end]),
    ...(lease.restoreMs === null ? [] : [t('activity.leases.restored', { time: shortSpan(i18n, lease.restoreMs) })]),
  ];
  return (
    <li data-lease-ended className="grid grid-cols-[16px_minmax(0,1fr)_auto] items-start gap-x-2.5 gap-y-0.5 border-t border-line px-4 py-2.5">
      <StateGlyph name="lent" className="mt-0.5" />
      <span className="min-w-0 [overflow-wrap:anywhere]">{lease.holder}</span>
      <time dateTime={new Date(lease.fromMs).toISOString()} className="text-xs leading-5 whitespace-nowrap text-fg-3 tabular-nums">
        {spanOf(i18n, lease.fromMs, lease.toMs, nowMs)}
      </time>
      <span className="col-span-2 col-start-2 text-xs leading-[18px] text-fg-3">{parts.join(`${SPACE}${MIDDLE_DOT}${SPACE}`)}</span>
    </li>
  );
}

/** How many ended leases show before "Show all". */
const SHOWN = 6;

/** The card. */
export function LeasesCard({ active, history, lentTodayMs, nowMs, resumes, pendingTakeBack, onTakeBack }: LeasesCardProps) {
  const { t, tn, format } = useI18n();
  const [all, setAll] = useState(false);
  return (
    <Card aria-labelledby="activity-leases" className="overflow-hidden">
      <CardHeader
        level={2}
        title={<span id="activity-leases">{t('activity.leases.title')}</span>}
        meta={
          lentTodayMs === null ? undefined : (
            <span>
              {t('activity.leases.today')} <b className="font-medium text-fg-2 tabular-nums">{format.duration(lentTodayMs)}</b> {t('activity.leases.lent')}
            </span>
          )
        }
      />
      {active.length === 0 ? (
        <div className="grid grid-cols-[16px_minmax(0,1fr)] items-start gap-x-2.5 gap-y-0.5 px-4 py-2.5" data-lease-none>
          <StateGlyph name="stopped" className="mt-0.5" />
          <span>{t('activity.leases.none')}</span>
          <span className="col-start-2 text-xs leading-[18px] text-fg-3">{t('activity.leases.noneBody')}</span>
        </div>
      ) : (
        active.map((lease) => (
          <ActiveLease key={lease.id} lease={lease} nowMs={nowMs} resumes={resumes} pending={pendingTakeBack} onTakeBack={onTakeBack} />
        ))
      )}
      {history === null ? (
        <p className={cn('m-0 flex gap-2 border-t border-line px-4 py-3 text-xs text-fg-3')}>
          <Icon icon={Info} size={14} className="mt-0.5" />
          {t('activity.leases.noHistory')}
        </p>
      ) : history.length === 0 ? (
        <p className="m-0 border-t border-line px-4 py-3 text-xs text-fg-3">{t('activity.leases.historyEmpty')}</p>
      ) : (
        <ul className="m-0 list-none p-0" aria-label={t('activity.leases.history')}>
          {(all ? history : history.slice(0, SHOWN)).map((lease) => (
            <EndedLease key={lease.id} lease={lease} nowMs={nowMs} />
          ))}
        </ul>
      )}
      {history !== null && history.length > SHOWN ? (
        <div className="border-t border-line px-3 py-1.5">
          <Button
            variant="ghost"
            size="sm"
            aria-expanded={all}
            onClick={() => {
              setAll(!all);
            }}
          >
            {all ? t('activity.leases.showFewer') : tn('activity.leases.showAll', history.length)}
          </Button>
        </div>
      ) : null}
    </Card>
  );
}

