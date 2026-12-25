// The start page: one sentence of state with at most three facts, the three values an app needs
// and a way to try them, how fast the model answers (or why that is not known), what the GPU holds,
// who has borrowed it, and what happened lately. It reads everything from the store the shell
// feeds; the buttons call the `IbApi`.
import { X } from 'lucide-react';
import { useMemo, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { useNavigate } from 'react-router';

import type { Dashboard, GatewayInfo, ProductSnapshot } from '../../api';
import { StateGlyph } from '../../components/state/StateGlyph';
import { Button, IconButton } from '../../components/ui/Button';
import { Skeleton } from '../../components/ui/Skeleton';
import { useApi, useAppState, useStore } from '../../app/AppContext';
import { crashAccessOf } from '../../app/crashGate';
import { borrowerHoldsGpu, liveStateOf, resumeAfterLease, type LiveState } from '../../app/liveState';
import { WIZARD } from '../../app/routes';
import { useI18n } from '../../i18n/react';
import { contextShortWords } from '../../lib/contextShort';
import { ConnectCard, type WaitKind } from './ConnectCard';
import { GapCard } from './GapCard';
import { HomeHead, StripFault, type HeadHandlers } from './HomeHead';
import { LeaseCard } from './LeaseCard';
import { MemoryCard } from './MemoryCard';
import { RecentCard } from './RecentCard';
import { RunningStrip } from './RunningStrip';
import { SpeedCard, type SpeedIdle } from './SpeedCard';
import { GoneCard, RunningSetupCard, SetupCard } from './StatusCards';
import { TakeBackDialog } from './TakeBackDialog';
import { gapReason } from './gapReason';
import { headOf, startTarget } from './headModel';
import { addressOf, contextOf, gpuMemoryOf, memoryPoolsOf, rowOf, savedOf, servedNamesOf } from './homeData';
import { speedRequestsOf } from '../speed/speedRequests';
import { recentEvents } from './recent';
import { stripOf } from './stripModel';
import { runningNowOf } from '../speed/speedLine';
import { useGateway, useRequestHistory, useSpeedHistory } from './useHomeData';
import { useHomeActions, type HomeActions } from './useHomeActions';

const MIB = 1024 * 1024;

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

/**
 * The main column and the rail beside it; one column below 1100 px. In a content area of 1500 px
 * and over the rail splits in two and the page stands in three columns (F8): `styles/globals.css`
 * lays the rail's cards out by the areas they name, and nothing below that width moves.
 */
function Columns({ main, rail }: { readonly main: ReactNode; readonly rail: ReactNode }) {
  return (
    <div className="ib-home-columns grid grid-cols-[minmax(0,1fr)_var(--ib-rail-w)] items-start gap-(--ib-gap) max-[1099px]:grid-cols-1">
      <div className="grid min-w-0 content-start gap-(--ib-gap)">{main}</div>
      <div className="ib-home-rail grid min-w-0 content-start gap-(--ib-gap)">{rail}</div>
    </div>
  );
}

/** Before the first answer of the daemon: the shape of the page, nothing invented. */
function HomeSkeleton() {
  const { t } = useI18n();
  return (
    <Page busy label={t('home.loading')}>
      <div className="mb-6 grid gap-2">
        <Skeleton className="h-7 w-64 max-w-full" />
        <Skeleton className="h-4 w-96 max-w-full" />
      </div>
      <Columns
        main={
          <>
            <Skeleton className="h-[280px] w-full" />
            <Skeleton className="h-[320px] w-full" />
          </>
        }
        rail={
          <>
            <Skeleton className="h-[220px] w-full" />
            <Skeleton className="h-[140px] w-full" />
          </>
        }
      />
    </Page>
  );
}

/** The words of a failed action, under the head: a status line with its way out, never a red card. */
function Failure({ words, onDismiss }: { readonly words: string; readonly onDismiss: () => void }) {
  const { t } = useI18n();
  return (
    <p role="alert" className="m-0 mt-3 flex items-start gap-2 text-bad-fg">
      <StateGlyph name="failed" className="mt-0.5" />
      <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">{words}</span>
      <IconButton icon={X} label={t('home.action.dismiss')} dense onClick={onDismiss} />
    </p>
  );
}

/**
 * The sentence of a model that stopped on its own, with the one question the daemon can answer:
 * `onWhy` opens the window's crash dialog on the folder the daemon named, and is `null` where there
 * is nothing to read — a start that failed has no crash folder of its own, and a shell that cannot
 * read one has no answer to offer.
 */
export function FailedNote({ words, onWhy }: { readonly words: string; readonly onWhy: (() => void) | null }) {
  const { t } = useI18n();
  return (
    <p className="m-0 mt-3 flex max-w-[72ch] flex-wrap items-center gap-x-2.5 gap-y-1 text-fg-2">
      <span className="min-w-0">{words}</span>
      {onWhy === null ? null : (
        <Button size="sm" variant="ghost" onClick={onWhy}>
          {t('crash.why')}
        </Button>
      )}
    </p>
  );
}

const WAIT: Readonly<Partial<Record<LiveState['kind'], WaitKind>>> = {
  none: 'none',
  loading: 'loading',
  restoring: 'restoring',
  sleeping: 'sleeping',
  lent: 'lent',
  failed: 'stopped',
  stopped: 'stopped',
  stopping: 'stopped',
};

/** Why the values do not answer. While loading is paused, no request wakes a model that is not loaded. */
function waitOf(kind: LiveState['kind'], paused: boolean): WaitKind | null {
  return paused && (kind === 'sleeping' || kind === 'stopped') ? 'paused' : (WAIT[kind] ?? null);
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
  readonly product: ProductSnapshot | null;
  readonly live: LiveState;
  readonly gateway: GatewayInfo | null;
  readonly actions: HomeActions;
  readonly daemonStopped: boolean;
}

/** The page while the daemon answers. */
function HomeView({ dashboard, product, live, gateway, actions, daemonStopped }: ViewProps) {
  const i18n = useI18n();
  const api = useApi();
  const store = useStore();
  const [confirming, setConfirming] = useState(false);
  const opener = useRef<HTMLElement | null>(null);
  const nowMs = useMemo(() => dashboard.sampled_at_ms ?? Date.now(), [dashboard]);
  const status = dashboard.status;
  const kind = live.kind;
  const row = rowOf(dashboard, live.model?.key ?? null);
  // The crash a person can ask about: the folder the daemon named, read by a shell that can read one.
  const crash = kind === 'failed' && status.recovery?.cause !== 'start_failure' ? crashAccessOf(dashboard, api) : null;
  const gap = kind === 'ready' ? status.request_telemetry.gap : null;
  const history = useSpeedHistory(kind === 'ready', status.process_generation);
  const ledger = useRequestHistory(kind === 'ready', status.process_generation);
  const target = startTarget(live, dashboard);
  const head = headOf({ live, dashboard, product, daemonStopped, nowMs }, i18n);
  const holders = status.lease.holders;
  const cacheBytes = status.hibernation.cache_usage?.bytes ?? 0;

  const start = (): void => {
    if (target !== null) actions.startModel(target);
  };
  const handlers: HeadHandlers = {
    onPick: actions.pickModel,
    onWake: start,
    onStart: start,
    onRetry: start,
    onCancel: actions.stopModel,
    onTakeBack: () => {
      const active = document.activeElement;
      opener.current = active instanceof HTMLElement ? active : null;
      setConfirming(true);
    },
    onStartAgain: actions.startDaemon,
    onLogs: () => {
      void api.shell.openLogs();
    },
    onStop: actions.stopModel,
    onRestart: actions.restartModel,
    onFallback: actions.fallbackModel,
  };
  const copyText = async (value: string): Promise<void> => {
    try {
      await navigator.clipboard.writeText(value);
    } catch (error) {
      actions.fail(i18n.t('home.action.copyFailed'));
      throw error;
    }
  };

  // The test row of the Connect card is in the strip of the running model now: the card is the three
  // values an app needs, nothing else. The Model row names the one served name a client should send
  // (the first of the alias list); the rest of the list stands in the row's tooltip.
  const connect = (
    <ConnectCard
      address={gateway === null ? null : addressOf(gateway)}
      model={kind === 'none' || live.model === null || borrowerHoldsGpu(live) ? null : servedNamesOf(row?.alias ?? '', live.model.key)}
      keyNotRequired={gateway?.auth === 'off'}
      dimAddress={kind !== 'ready' && kind !== 'sleeping'}
      dimModel={kind !== 'ready' && kind !== 'sleeping'}
      wait={waitOf(kind, dashboard.status.model_loading_paused)}
      onCopy={copyText}
    />
  );

  // With no model the card with the one action ("set up") comes first, ahead of the address nothing answers on yet.
  const speed =
    kind === 'none' ? (
      <SetupCard jobs={product?.jobs ?? []} />
    ) : gap !== null ? (
      <GapCard
        reason={gapReason(gap.code, gap.reason, i18n)}
        counts={{
          inFlight: status.request_telemetry.gateway.in_flight,
          waiting: status.hibernation.queued_requests,
          lastMinute: status.request_telemetry.gateway.started_1m,
          lastHour: status.request_telemetry.gateway.started_1h,
          failed: status.request_telemetry.gateway.failed,
        }}
      />
    ) : (
      <SpeedCard
        history={history}
        measured={speedRequestsOf(dashboard.telemetry, ledger)}
        idle={IDLE[kind] ?? 'idle'}
        running={runningNowOf(dashboard.telemetry)}
        nowMs={nowMs}
      />
    );

  const memoryBytes = product?.hardware.memory_bytes ?? null;
  const installedMib = memoryBytes === null ? null : Math.round(memoryBytes / MIB);
  const gpu = gpuMemoryOf(dashboard);
  const rail = (
    <>
      <div className="min-w-0">
        <MemoryCard
          gpu={gpu}
          gpuName={dashboard.gpu?.name === undefined || dashboard.gpu.name === '' ? (product?.hardware.gpu[0]?.name ?? null) : dashboard.gpu.name}
          pools={memoryPoolsOf(dashboard, gpu, installedMib)}
          hasModel={kind !== 'none'}
          context={contextOf(dashboard, row)}
          showContext={kind === 'ready'}
          installedMib={installedMib}
          saved={savedOf(live, status, cacheBytes)}
        />
      </div>
      <div className="min-w-0">
        <LeaseCard
          holders={holders.map((holder) => ({ id: holder.id, holder: holder.holder, pid: holder.pid, reason: holder.reason, sinceMs: holder.since_ms }))}
          nowMs={nowMs}
          resumes={resumeAfterLease(dashboard, live)}
        />
      </div>
      <div className="min-w-0">
        <RecentCard items={recentEvents(dashboard, nowMs, i18n)} nowMs={nowMs} />
      </div>
    </>
  );

  // The words under the row, in both of its shapes: a failed action, and the sentence of a model
  // that stopped on its own.
  const notes =
    actions.failure === null && kind !== 'failed'
      ? null
      : (
          <>
            {actions.failure === null ? null : <Failure words={actions.failure} onDismiss={actions.clearFailure} />}
            {kind === 'failed' ? (
              <FailedNote
                words={contextShortWords(i18n, status) ?? i18n.t(status.recovery?.cause === 'start_failure' ? 'home.failed.startFailed' : 'home.failed.exited')}
                onWhy={
                  crash === null
                    ? null
                    : () => {
                        store.dispatch({ kind: 'show-crash', path: crash.path });
                      }
                }
              />
            ) : null}
          </>
        );
  const stripModel = stripOf({ live, dashboard, head, history, requests: speedRequestsOf(dashboard.telemetry, ledger).requests, nowMs, speedNotReported: gap !== null }, i18n);
  return (
    <Page>
      {stripModel === null ? (
        <HomeHead head={head} handlers={handlers} pending={actions.pending} current={borrowerHoldsGpu(live) ? '' : (live.model?.key ?? '')}>
          {notes}
        </HomeHead>
      ) : (
        <RunningStrip
          key={stripModel.key}
          strip={stripModel}
          handlers={handlers}
          pending={actions.pending}
          testModel={kind === 'ready' ? stripModel.key : null}
          speedNotReported={gap !== null}
        >
          {head.fault === null ? (
            notes
          ) : (
            <>
              <StripFault head={head} />
              {notes}
            </>
          )}
        </RunningStrip>
      )}
      <Columns
        main={
          <>
            {kind === 'none' ? null : <RunningSetupCard jobs={product?.jobs ?? []} />}
            {kind === 'none' ? speed : connect}
            {kind === 'none' ? connect : speed}
          </>
        }
        rail={rail}
      />
      {/* Task 25 mounts the memory-check dialog here: it opens on the structured reply of a refused start. */}
      <TakeBackDialog
        open={confirming}
        onOpenChange={setConfirming}
        holders={holders.map((holder) => holder.holder)}
        onConfirm={actions.takeGpuBack}
        opener={opener}
      />
    </Page>
  );
}

/** The page while the daemon does not answer: what happened and the way back, nothing stale. */
function GoneView({ live, product, actions, daemonStopped }: Pick<ViewProps, 'live' | 'product' | 'actions' | 'daemonStopped'>) {
  const i18n = useI18n();
  const api = useApi();
  const head = headOf({ live, dashboard: null, product, daemonStopped, nowMs: 0 }, i18n);
  const handlers: HeadHandlers = {
    onStartAgain: actions.startDaemon,
    onLogs: () => {
      void api.shell.openLogs();
    },
  };
  return (
    <Page>
      <HomeHead head={head} handlers={handlers} pending={actions.pending}>
        {actions.failure === null ? null : <Failure words={actions.failure} onDismiss={actions.clearFailure} />}
      </HomeHead>
      <GoneCard stoppedByUser={daemonStopped} />
    </Page>
  );
}

/** The page while nothing is set up and no daemon runs (it starts with the first model): the way on is the setup. */
function SetUpView({ live, product, actions }: Pick<ViewProps, 'live' | 'product' | 'actions'>) {
  const i18n = useI18n();
  const navigate = useNavigate();
  const head = headOf({ live, dashboard: null, product, daemonStopped: false, nowMs: 0 }, i18n);
  const handlers: HeadHandlers = {
    onSetUp: () => {
      void navigate(WIZARD.path);
    },
  };
  return (
    <Page>
      <HomeHead head={head} handlers={handlers} pending={actions.pending}>
        {actions.failure === null ? null : <Failure words={actions.failure} onDismiss={actions.clearFailure} />}
      </HomeHead>
      <SetupCard jobs={product?.jobs ?? []} />
    </Page>
  );
}

/** The start screen. */
export function Home() {
  const connection = useAppState((state) => state.connection);
  const dashboard = useAppState((state) => state.dashboard);
  const product = useAppState((state) => state.product);
  const daemonStopped = useAppState((state) => state.daemonStopped);
  const gateway = useGateway();
  const actions = useHomeActions();
  // A late answer is still the last known state: only a daemon that is gone has none to show.
  const live = useMemo(
    () => liveStateOf({ connection: connection === 'lost' ? 'connected' : connection, dashboard, product }),
    [connection, dashboard, product],
  );
  if (live.kind === 'gone') return <GoneView live={live} product={product} actions={actions} daemonStopped={daemonStopped} />;
  if (live.kind === 'none' && dashboard === null) return <SetUpView live={live} product={product} actions={actions} />;
  if (dashboard === null) return <HomeSkeleton />;
  return <HomeView dashboard={dashboard} product={product} live={live} gateway={gateway} actions={actions} daemonStopped={daemonStopped} />;
}
