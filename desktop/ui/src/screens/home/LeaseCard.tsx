// The GPU-lease card. It is always there: an idle card says that other apps may borrow the card; a
// lease names who has it, since when, and what happens afterwards. Taking the GPU back is the page
// head's button (it asks first); this card only says where that leads.
import { Card, CardHeader } from '../../components/ui/Card';
import { StateGlyph } from '../../components/state/StateGlyph';
import { useI18n } from '../../i18n/react';
import { MIDDLE_DOT } from '../../lib/symbols';
import type { AfterLease } from '../../app/liveState';

/** One holder of a lease as the daemon reports it. */
export interface LeaseHolder {
  readonly id: string;
  readonly holder: string;
  readonly pid: number;
  readonly reason: string | null;
  readonly sinceMs: number;
}

interface LeaseCardProps {
  readonly holders: readonly LeaseHolder[];
  /** The daemon's clock at the sample, so durations never drift against the screen's own. */
  readonly nowMs: number;
  /** The model that loads again afterwards (`resumeAfterLease`): its name, `'none'` when nothing does, `null` when unnamed. */
  readonly resumes: AfterLease;
}

function Holder({ holder }: { readonly holder: LeaseHolder }) {
  const { t, format } = useI18n();
  const asked = t('home.lease.asked', { time: format.clock(holder.sinceMs) });
  const line = holder.reason === null || holder.reason === '' ? asked : `${asked} ${MIDDLE_DOT} ${holder.reason}`;
  return (
    <div className="grid grid-cols-[16px_minmax(0,1fr)_auto] items-start gap-x-2.5 gap-y-1">
      <StateGlyph name="lent" className="mt-0.5" />
      <b className="min-w-0 font-medium [overflow-wrap:anywhere]">{holder.holder}</b>
      <span className="text-xs text-fg-3 tabular-nums">{t('home.lease.pid', { pid: holder.pid })}</span>
      <span className="col-span-2 col-start-2 text-xs leading-[18px] text-fg-3">{line}</span>
    </div>
  );
}

/** The card. */
export function LeaseCard({ holders, nowMs, resumes }: LeaseCardProps) {
  const { t, format } = useI18n();
  const first = holders[0];
  return (
    <Card aria-labelledby="home-lease">
      <CardHeader level={2} title={<span id="home-lease">{t('home.lease.title')}</span>} meta={first === undefined ? undefined : t('home.lease.active')} />
      <div className="p-4">
        {first === undefined ? (
          <div className="grid grid-cols-[16px_minmax(0,1fr)] items-start gap-x-2.5 gap-y-1">
            <StateGlyph name="stopped" className="mt-0.5" />
            <span>{t('home.lease.none')}</span>
            <span className="col-start-2 text-xs leading-[18px] text-fg-3">{t('home.lease.noneBody')}</span>
          </div>
        ) : (
          <>
            <div className="grid gap-3">
              {holders.map((holder) => (
                <Holder key={holder.id} holder={holder} />
              ))}
            </div>
            <dl className="m-0 mt-3 grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-xs leading-[18px]">
              <dt className="text-fg-3">{t('home.lease.runningFor')}</dt>
              <dd className="m-0 tabular-nums">{format.duration(nowMs - first.sinceMs)}</dd>
              <dt className="text-fg-3">{t('home.lease.after')}</dt>
              <dd className="m-0">{resumes.kind === 'none' ? t('home.lease.afterBodyNone') : resumes.kind === 'unnamed' ? t('home.lease.afterBodyAny') : t('home.lease.afterBody', { model: resumes.name })}</dd>
            </dl>
            <p className="m-0 mt-3 text-xs leading-[18px] text-fg-3">{t('home.lease.takeBackNote')}</p>
          </>
        )}
      </div>
    </Card>
  );
}
