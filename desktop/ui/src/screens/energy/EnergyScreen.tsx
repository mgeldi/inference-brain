// The Energy page: what the CPU and the GPU used over a day, a week, a month, a year or any two
// dates, and what it cost. The daemon records it all the time it runs (a ledger that outlives the
// window and the launch), prices every hour at the price that applied then, and answers this page
// with the totals, the buckets and who had the machine; the page picks fields and draws them. It
// opens on this month, cost first. A period the daemon did not run in is "not measured", never a
// zero, and the page says how much of it was measured. A daemon that keeps no ledger (an older one)
// is told in a sentence, with no period to pick and no price to set; a read that failed is an
// error with a way to try again.
import { useMemo, useRef, useState } from 'react';
import type { ReactNode } from 'react';

import type { Dashboard } from '../../api';
import { useAppState, useDashboard, useLive } from '../../app/AppContext';
import { Button } from '../../components/ui/Button';
import { Card, CardBody } from '../../components/ui/Card';
import { Skeleton } from '../../components/ui/Skeleton';
import { useI18n } from '../../i18n/react';
import { GoneCard } from '../home/StatusCards';
import { ByModelCard } from './ByModelCard';
import { ChartCard } from './ChartCard';
import { nextMidnight, useRenderAfter } from './clock';
import { EnergyHead } from './EnergyHead';
import { noEnergyCounter } from './format';
import { checkCustom, dateValue, periodOf, shift, type CustomError, type Period, type PeriodKind } from './period';
import { PriceDialog } from './PriceDialog';
import { RatesCard } from './RatesCard';
import { SummaryCard } from './SummaryCard';
import { useEnergyPage } from './useEnergyPage';

/** The page's column and padding: the same frame as every screen. */
function Page({ children, busy = false, label }: { readonly children: ReactNode; readonly busy?: boolean; readonly label?: string }) {
  return (
    <div
      aria-busy={busy ? true : undefined}
      aria-label={label}
      className="ib-page-frame pt-(--ib-content-pad-top) pb-12"
    >
      {children}
    </div>
  );
}

/** Two cards of a row: side by side from 1100 px, one under the other below. */
function Pair({ children }: { readonly children: ReactNode }) {
  return <div className="grid grid-cols-2 items-start gap-(--ib-gap) max-[1099px]:grid-cols-1">{children}</div>;
}

/** Before the first answer of the daemon: the shape of the page, nothing invented. */
function EnergySkeleton() {
  const { t } = useI18n();
  return (
    <Page busy label={t('energy.loading')}>
      <div className="mb-6 grid gap-2">
        <Skeleton className="h-7 w-48 max-w-full" />
        <Skeleton className="h-4 w-80 max-w-full" />
      </div>
      <div className="grid gap-(--ib-gap)">
        <Skeleton className="h-[170px] w-full" />
        <Skeleton className="h-[280px] w-full" />
      </div>
    </Page>
  );
}

interface CustomRange {
  readonly from: string;
  readonly to: string;
  /** The last two dates that were a period: the page keeps its data while the fields are not. */
  readonly period: Period;
}

/** The custom range the page opens it on: the first of this month to today. */
function customStart(nowMs: number): CustomRange {
  const month = periodOf('month', nowMs);
  const from = dateValue(month.fromMs);
  const to = dateValue(nowMs);
  return { from, to, period: checkCustom(from, to).period ?? month };
}

function EnergyView({ dashboard, noCounter }: { readonly dashboard: Pick<Dashboard, 'energy' | 'models'>; readonly noCounter: boolean }) {
  const { t } = useI18n();
  const nowMs = Date.now();
  const [kind, setKind] = useState<PeriodKind>('month');
  const [anchor, setAnchor] = useState(nowMs);
  const [custom, setCustom] = useState<CustomRange>(() => customStart(nowMs));
  const [rangeError, setRangeError] = useState<CustomError | null>(null);
  const [pricing, setPricing] = useState(false);
  const opener = useRef<HTMLElement | null>(null);

  const period = useMemo(() => (kind === 'custom' ? custom.period : periodOf(kind, anchor)), [kind, anchor, custom.period]);
  // what the head says of now (Next, Today, the last date a range may name) changes at these moments, and no tick renders the page
  useRenderAfter([period.fromMs, period.toMs, nextMidnight(nowMs)]);
  const ledger = dashboard.energy;
  const tariff = ledger?.tariff ?? null;
  const priceKey = `${String(tariff?.per_kwh ?? '')}|${tariff?.currency ?? ''}|${String(tariff?.since_ms ?? '')}`;
  const supported = ledger !== null;
  const page = useEnergyPage(period, priceKey, supported);

  const edit = (from: string, to: string): void => {
    const checked = checkCustom(from, to);
    setRangeError(checked.error);
    setCustom((before) => ({ from, to, period: checked.period ?? before.period }));
  };
  const persistence = ledger?.persistence.status;

  return (
    <Page>
      <EnergyHead
        picking={supported}
        period={period}
        nowMs={nowMs}
        kind={kind}
        onKind={setKind}
        onStep={(direction) => {
          setAnchor(shift(period, direction).fromMs);
        }}
        onToday={() => {
          setAnchor(Date.now());
        }}
        from={custom.from}
        to={custom.to}
        error={rangeError}
        onFrom={(value) => {
          edit(value, custom.to);
        }}
        onTo={(value) => {
          edit(custom.from, value);
        }}
      >
        {persistence === 'locked' || persistence === 'failed' ? (
          <p role="status" className="m-0 mt-3 text-warn-fg" data-persistence>
            {t('energy.persistence')}
          </p>
        ) : null}
      </EnergyHead>
      {!supported ? (
        <Card>
          <CardBody>
            <p className="m-0 text-fg-3" data-unavailable>
              {t('energy.unavailable')}
            </p>
          </CardBody>
        </Card>
      ) : page.failed ? (
        <Card>
          <CardBody>
            <div className="grid justify-items-start gap-2.5" role="alert" data-failed>
              <p className="m-0 text-fg-2">{t('energy.failed')}</p>
              <Button size="sm" onClick={page.retry}>
                {t('energy.retry')}
              </Button>
            </div>
          </CardBody>
        </Card>
      ) : (
        <div className="grid gap-(--ib-gap)">
          <SummaryCard
            period={period}
            history={page.history}
            onEditPrice={() => {
              const focused = document.activeElement;
              opener.current = focused instanceof HTMLElement ? focused : null;
              setPricing(true);
            }}
          />
          <ChartCard period={period} history={page.history} />
          <Pair>
            <ByModelCard history={page.history} />
            <RatesCard models={dashboard.models.models} noCounter={noCounter} />
          </Pair>
        </div>
      )}
      {supported ? <PriceDialog open={pricing} onOpenChange={setPricing} opener={opener} /> : null}
    </Page>
  );
}

/** The Energy screen. */
export function EnergyScreen() {
  const { t } = useI18n();
  // The ledger and the rows the page shows, and a flag for the one figure of the board it reads.
  const dashboard = useDashboard('energy', 'models');
  const noCounter = useAppState((state) => noEnergyCounter(state.dashboard?.gpu));
  const daemonStopped = useAppState((state) => state.daemonStopped);
  // A late answer is still the last known state: only a daemon that is gone has none to show.
  const live = useLive({ lateIsKnown: true });
  if (live.kind === 'gone') {
    return (
      <Page>
        <h1 className="m-0 mb-6 text-xl font-semibold">{t('energy.title')}</h1>
        <GoneCard stoppedByUser={daemonStopped} />
      </Page>
    );
  }
  if (dashboard === null) return <EnergySkeleton />;
  return <EnergyView dashboard={dashboard} noCounter={noCounter} />;
}
