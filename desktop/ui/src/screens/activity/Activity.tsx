// The Activity screen: what the model, the card and the gateway have been doing. Speed and energy
// side by side (the two charts share one time range), the requests per endpoint, the GPU leases, the
// events, the gateway's counters and the log. It reads the dashboard from the store the shell feeds;
// the hour of samples, a persisted day, the lease history, the counters, the log and the energy
// ledger's answer for the range are pulled by the cards that draw them and only while the window is
// shown; the electricity price is the daemon's tariff (the dashboard's `energy` component). What the
// daemon cannot tell yet (earlier leases, the log) is said in the card, never drawn as a zero.
import { useMemo, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { useNavigate } from 'react-router';

import type { Dashboard } from '../../api';
import { useApi, useAppState, useStore } from '../../app/AppContext';
import { crashAccessOf } from '../../app/crashGate';
import { liveStateOf, resumeAfterLease, type LiveState } from '../../app/liveState';
import { SETTINGS } from '../../app/routes';
import { Skeleton } from '../../components/ui/Skeleton';
import { useI18n } from '../../i18n/react';
import { speedRequestsOf } from '../speed/speedRequests';
import { gapReason } from '../home/gapReason';
import { GoneCard } from '../home/StatusCards';
import { TakeBackDialog } from '../home/TakeBackDialog';
import { useRequestHistory, useSpeedHistory } from '../home/useHomeData';
import { useHomeActions } from '../home/useHomeActions';
import type { SpeedIdle } from '../home/SpeedCard';
import { ActivityHead } from './ActivityHead';
import { EndpointsCard } from './EndpointsCard';
import { EnergyCard } from './EnergyCard';
import { EventsCard } from './EventsCard';
import { GatewayCard } from './GatewayCard';
import { LeasesCard } from './LeasesCard';
import { LogCard } from './LogCard';
import { SpeedCard } from './SpeedCard';
import { endpointRows } from './endpoints';
import { eventRows } from './events';
import { gatewayFacts } from './gateway';
import { leaseRows, lentToday } from './leases';
import { Failure } from './parts';
import { PriceDialog } from '../energy/PriceDialog';
import { clampZoom, zoomSpanMs, type ZoomWindow } from '../../components/charts/zoom';
import { rollingMedian, trendWindowMs } from '../../components/charts/trend';
import {
  RANGE_MS,
  availableRanges,
  defaultRange,
  gridOf,
  leaseGaps,
  speedModelOf,
  type RangeId,
} from './series';
import { useCounters, useLeaseHistory, useLongHistory } from './useActivityData';
import { useEnergyHistory } from './useEnergyHistory';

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

/** Two cards of a row: side by side from 1100 px, one under the other below. Charts share a height. */
function Pair({ children, even = false }: { readonly children: ReactNode; readonly even?: boolean }) {
  return <div className={`grid grid-cols-2 gap-(--ib-gap) max-[1099px]:grid-cols-1 ${even ? 'items-stretch' : 'items-start'}`}>{children}</div>;
}

/** Before the first answer of the daemon: the shape of the page, nothing invented. */
function ActivitySkeleton() {
  const { t } = useI18n();
  return (
    <Page busy label={t('activity.loading')}>
      <div className="mb-6 grid gap-2">
        <Skeleton className="h-7 w-48 max-w-full" />
        <Skeleton className="h-4 w-80 max-w-full" />
      </div>
      <div className="grid gap-(--ib-gap)">
        <Pair>
          <Skeleton className="h-[330px] w-full" />
          <Skeleton className="h-[330px] w-full" />
        </Pair>
        <Pair>
          <Skeleton className="h-[220px] w-full" />
          <Skeleton className="h-[220px] w-full" />
        </Pair>
      </div>
    </Page>
  );
}

const IDLE: Readonly<Partial<Record<LiveState['kind'], SpeedIdle>>> = {
  loading: 'loading',
  restoring: 'loading',
  lent: 'lent',
  sleeping: 'sleeping',
  failed: 'stopped',
  stopped: 'stopped',
  stopping: 'stopped',
};

interface ViewProps {
  readonly dashboard: Dashboard;
  readonly live: LiveState;
}

/** The page while the daemon answers. */
function ActivityView({ dashboard, live }: ViewProps) {
  const i18n = useI18n();
  const navigate = useNavigate();
  const api = useApi();
  const store = useStore();
  const actions = useHomeActions();
  const status = dashboard.status;
  // The crash the rows of the event list can ask about: the folder the daemon named, read by a shell that can read one.
  const crash = crashAccessOf(dashboard, api);
  const nowMs = useMemo(() => dashboard.sampled_at_ms ?? Date.now(), [dashboard]);
  const holders = status.lease.holders;
  const active = useMemo(
    () => holders.map((holder) => ({ id: holder.id, holder: holder.holder, pid: holder.pid, reason: holder.reason, sinceMs: holder.since_ms })),
    [holders],
  );

  // The reads of the page.
  const hour = useSpeedHistory(live.kind === 'ready', status.process_generation);
  const speedLog = useRequestHistory(live.kind === 'ready', status.process_generation);
  const day = useLongHistory();
  const leaseHistory = useLeaseHistory(active.map((lease) => lease.id).join(','));
  const counters = useCounters();
  const product = useAppState((state) => state.product);

  // The range of both charts.
  const [chosen, setChosen] = useState<RangeId | null>(null);
  const ledger = dashboard.energy;
  const ranges = useMemo(() => availableRanges(hour, day, ledger, nowMs), [hour, day, ledger, nowMs]);
  const range = chosen !== null && ranges.includes(chosen) ? chosen : defaultRange(ranges);
  const history = range === 'd1' ? day : hour;
  const rangeMs = RANGE_MS[range];
  const grid = useMemo(() => gridOf(history, rangeMs, nowMs), [history, rangeMs, nowMs]);
  // The requests the figures are worked out of, and the figures themselves: the engine's own
  // per-request speed where it has one, the 5 s samples of the ring only as its fallback.
  const measured = useMemo(() => speedRequestsOf(dashboard.telemetry, speedLog), [dashboard.telemetry, speedLog]);
  const fromMs = grid.times[0] ?? grid.endMs;
  const toMs = grid.endMs;
  const speed = useMemo(() => speedModelOf(grid, measured.requests, fromMs, toMs), [grid, measured, fromMs, toMs]);
  const energy = useEnergyHistory(range, `${String(ledger?.tariff?.per_kwh ?? '')}|${ledger?.tariff?.currency ?? ''}|${String(ledger?.tariff?.since_ms ?? '')}`, ledger !== null);
  const gaps = useMemo(
    () => leaseGaps(grid, leaseHistory?.leases ?? [], active, nowMs),
    [grid, leaseHistory, active, nowMs],
  );

  // One zoom for all the time charts of the page: a drag opens it, a preset, Esc, double-click
  // and "Reset zoom" close it. The trend window follows the visible span, and its median is
  // computed over what the chart draws — the requests, or the samples of an engine that reports
  // none — breaking where they stopped for longer than the window.
  const [zoom, setZoom] = useState<ZoomWindow | null>(null);
  const openZoom = useMemo(() => clampZoom(zoom, fromMs, toMs), [zoom, fromMs, toMs]);
  const trendMs = trendWindowMs(zoomSpanMs(openZoom, fromMs, toMs));
  const chartTimes = speed.series.times.length === 0 ? grid.times : speed.series.times;
  const trend = useMemo(() => rollingMedian(chartTimes, speed.series.decode, trendMs), [chartTimes, speed, trendMs]);
  const pickRange = (next: RangeId): void => {
    setChosen(next);
    setZoom(null);
  };

  const gap = live.kind === 'ready' ? status.request_telemetry.gap : null;
  // How many requests of the range the figures read, and whether the daemon's list is at its cap, so
  // the count of a longer range is a floor and not the whole of it.
  const atCap = measured.requests.length >= measured.cap;
  const requests =
    history === null || speed.requests === null
      ? null
      : {
          count: speed.requests,
          // The `+` says "at least": the range holds every request the daemon remembers, and it
          // remembers no more than the cap. A range that is shorter than the list counts exactly.
          capped: atCap && speed.requests >= measured.requests.length,
        };
  const rows = useMemo(() => endpointRows(dashboard, live, product, speed.average), [dashboard, live, product, speed.average]);
  const events = useMemo(() => eventRows(dashboard, i18n), [dashboard, i18n]);
  const records = leaseHistory?.leases;

  // The two confirmations: taking the card back, and the price.
  const [confirming, setConfirming] = useState(false);
  const [pricing, setPricing] = useState(false);
  const opener = useRef<HTMLElement | null>(null);
  const priceOpener = useRef<HTMLElement | null>(null);

  const askTakeBack = (): void => {
    const focused = document.activeElement;
    opener.current = focused instanceof HTMLElement ? focused : null;
    setConfirming(true);
  };
  const toDiagnostics = (): void => {
    void navigate(SETTINGS.path);
    // The section is on the next page: scroll to it once that page has drawn.
    let tries = 0;
    const find = (): void => {
      const section = document.getElementById('diagnostics');
      if (section !== null) section.scrollIntoView({ block: 'start' });
      else if (tries++ < 20) window.setTimeout(find, 50);
    };
    window.setTimeout(find, 0);
  };

  return (
    <Page>
      <ActivityHead range={range} ranges={ranges} onRange={pickRange} zoom={openZoom} onZoomReset={() => { setZoom(null); }} nowMs={nowMs}>
        {actions.failure === null ? null : <Failure words={actions.failure} onDismiss={actions.clearFailure} />}
      </ActivityHead>
      <div className="grid gap-(--ib-gap)">
        <Pair even>
          <SpeedCard
            grid={grid}
            figures={speed}
            range={range}
            requests={requests}
            notReported={gap === null ? null : gapReason(gap.code, gap.reason, i18n)}
            idle={history === null ? (IDLE[live.kind] ?? 'idle') : 'idle'}
            hourOnly={range === 'd1' && day === null}
            gaps={gaps}
            nowMs={nowMs}
            trend={trend}
            trendMs={trendMs}
            zoom={openZoom}
            onZoom={setZoom}
          />
          <EnergyCard
            range={range}
            read={energy}
            supported={ledger !== null}
            nowMs={nowMs}
            zoom={openZoom}
            onZoom={setZoom}
            onEditPrice={() => {
              const focused = document.activeElement;
              priceOpener.current = focused instanceof HTMLElement ? focused : null;
              setPricing(true);
            }}
          />
        </Pair>
        <Pair>
          <EndpointsCard rows={rows} counters={counters} />
          <LeasesCard
            active={active}
            history={records === undefined ? null : leaseRows(records)}
            lentTodayMs={records === undefined ? null : lentToday(records, active.map((lease) => lease.sinceMs), nowMs)}
            nowMs={nowMs}
            resumes={resumeAfterLease(dashboard, live)}
            pendingTakeBack={actions.pending === 'takeBack'}
            onTakeBack={askTakeBack}
          />
        </Pair>
        <div className="grid grid-cols-[minmax(0,1fr)_var(--ib-rail-w)] items-start gap-(--ib-gap) max-[1099px]:grid-cols-1">
          <EventsCard
            rows={events}
            nowMs={nowMs}
            onWhy={
              crash === null
                ? undefined
                : () => {
                    store.dispatch({ kind: 'show-crash', path: crash.path });
                  }
            }
          />
          <GatewayCard facts={gatewayFacts(dashboard)} counters={counters} countersSupported={api.activity?.counters !== undefined} />
        </div>
        <LogCard
          onOpenFolder={() => {
            void api.shell.openLogs();
          }}
          onDiagnostics={toDiagnostics}
        />
      </div>
      <TakeBackDialog
        open={confirming}
        onOpenChange={setConfirming}
        holders={holders.map((holder) => holder.holder)}
        onConfirm={actions.takeGpuBack}
        opener={opener}
      />
      <PriceDialog open={pricing} onOpenChange={setPricing} opener={priceOpener} />
    </Page>
  );
}

/** The Activity screen. */
export function Activity() {
  const { t } = useI18n();
  const connection = useAppState((state) => state.connection);
  const dashboard = useAppState((state) => state.dashboard);
  const product = useAppState((state) => state.product);
  const daemonStopped = useAppState((state) => state.daemonStopped);
  // A late answer is still the last known state: only a daemon that is gone has none to show.
  const live = useMemo(
    () => liveStateOf({ connection: connection === 'lost' ? 'connected' : connection, dashboard, product }),
    [connection, dashboard, product],
  );
  if (live.kind === 'gone') {
    return (
      <Page>
        <h1 className="m-0 mb-6 text-xl font-semibold">{t('activity.title')}</h1>
        <GoneCard stoppedByUser={daemonStopped} />
      </Page>
    );
  }
  if (dashboard === null) return <ActivitySkeleton />;
  return <ActivityView dashboard={dashboard} live={live} />;
}
