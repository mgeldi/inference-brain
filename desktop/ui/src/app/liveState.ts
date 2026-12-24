// What the sidebar's live-model card and the announcements say, worked out from the dashboard: the
// one global state of the app (ready, loading, restoring, sleeping, lent, failed, stopped, none,
// or the daemon itself not answering). Pure, so that a test can run it over every scenario file.
import type { Dashboard, ProductSnapshot } from '../api';
import type { GlyphName } from '../components/state/glyphs';
import type { I18n, MessageKey } from '../i18n';
import { MIDDLE_DOT } from '../lib/symbols';
import type { Connection } from './store';

export type LiveKind =
  | 'ready'
  | 'loading'
  | 'restoring'
  | 'sleeping'
  | 'lent'
  | 'failed'
  | 'stopped'
  | 'none'
  | 'stopping'
  | 'connecting'
  | 'reconnecting'
  | 'gone';

/** One fact after the state label: a catalog key and the values that fill it. */
export interface Detail {
  readonly key: MessageKey;
  readonly values?: Readonly<Record<string, string | number>>;
}

/** A catalog model by its key and shown name. */
export interface ModelRef {
  readonly key: string;
  readonly name: string;
}

/** What a lent GPU says beyond its kind: to whom, and whether the daemon's own model is on it. */
export interface Lent {
  /** The distinct names of the borrowers, in the order they asked. */
  readonly to: readonly string[];
  /**
   * The daemon's own model is on the card, or was when the lease began and comes back after it: the
   * daemon unloads its model at the first lease (`status.model` is then empty for the whole lease)
   * and names the one the last lease's end restores (`status.lease.restores`). When neither holds,
   * what stands on the card is the borrower's and nothing of the daemon's returns by itself.
   */
  readonly modelLoaded: boolean;
}

export interface LiveState {
  readonly kind: LiveKind;
  readonly glyph: GlyphName;
  /** The key of the state's name (`state.ready`). */
  readonly label: MessageKey;
  /**
   * The model the state is about, by catalog key and shown name, or `null` when there is none. It is
   * the daemon's own record — the model that runs, else the one remembered, failed or last asked
   * for — and **not** a statement of what is on the GPU: while the card is lent and `lent.modelLoaded`
   * is `false` it is only the model last requested, and a screen shows it as "not loaded"
   * (`borrowerHoldsGpu`).
   */
  readonly model: ModelRef | null;
  /** Set while the GPU is lent; `null` in every other state. */
  readonly lent: Lent | null;
  readonly details: readonly Detail[];
}

/**
 * The card is lent and none of the daemon's own models is on it: what stands there is the
 * borrower's. The state's main fact is then the lease, and `model` is secondary information at most
 * ("last requested, not loaded") — never the identity of what is on the GPU.
 */
export function borrowerHoldsGpu(live: LiveState): boolean {
  return live.lent !== null && !live.lent.modelLoaded;
}

/**
 * What loads again when the lease ends, for the "Afterwards" line of the lease cards: the model the
 * daemon itself means to restore (`lease.resume`, by its display name); nothing (`'none'`) while the
 * borrower holds the card and none of the daemon's models was loaded — then nothing comes back by
 * itself, and naming the last requested model there would be a promise the daemon never made; and
 * `unnamed` for an older daemon that states no resume and no model.
 */
export type AfterLease = { readonly kind: 'model'; readonly name: string } | { readonly kind: 'none' } | { readonly kind: 'unnamed' };

export function resumeAfterLease(dashboard: Pick<Dashboard, 'status' | 'models'>, live: LiveState): AfterLease {
  const key = dashboard.status.lease.resume?.model ?? dashboard.status.lease.restores ?? null;
  if (key !== null) {
    const row = dashboard.models.models.find((candidate) => candidate.key === key);
    return { kind: 'model', name: row === undefined || row.display_name.trim() === '' ? key : row.display_name };
  }
  if (borrowerHoldsGpu(live)) return { kind: 'none' };
  return live.model === null ? { kind: 'unnamed' } : { kind: 'model', name: live.model.name };
}

const GLYPH: Readonly<Record<LiveKind, GlyphName>> = {
  ready: 'ready',
  loading: 'loading',
  restoring: 'restoring',
  sleeping: 'sleeping',
  lent: 'lent',
  failed: 'failed',
  stopped: 'stopped',
  none: 'none',
  stopping: 'loading',
  connecting: 'loading',
  reconnecting: 'loading',
  gone: 'failed',
};

const LABEL: Readonly<Record<LiveKind, MessageKey>> = {
  ready: 'state.ready',
  loading: 'state.loading',
  restoring: 'state.restoring',
  sleeping: 'state.sleeping',
  lent: 'state.lent',
  failed: 'state.failed',
  stopped: 'state.stopped',
  none: 'state.notSetUp',
  stopping: 'state.stopping',
  connecting: 'state.connecting',
  reconnecting: 'state.reconnecting',
  gone: 'state.gone',
};

type Status = Dashboard['status'];

/** The parts of the dashboard the app's state is worked out of: nothing else of it changes the state. */
export type LiveDashboard = Pick<Dashboard, 'status' | 'models' | 'gpu' | 'fit_machine'>;

/** Whether the GPU is in a borrower's hands: a lease is held, or the daemon says it is leased. */
function isLent(status: Status): boolean {
  return status.hibernation.state === 'leased' || status.lease.holders.length > 0;
}

/**
 * The model a state is about: the running one, else the one remembered, failed or asked for last.
 * While a transition runs that asked for a model, it is about that one: in the first moments of a
 * switch the daemon still names the model it is stopping, and its card read "Loading".
 */
function modelKey(status: Status): string | null {
  const asked = status.transition?.state === 'running' ? status.transition.requested_model : null;
  const key =
    (asked === '' ? null : asked) ??
    status.model ??
    status.hibernation.remembered_model ??
    status.recovery?.failed_model ??
    status.transition?.requested_model ??
    null;
  return key === null || key === '' ? null : key;
}

/**
 * The model a start would load when nothing says which one the state is about: the catalog's
 * default, else its first model. A catalog that holds a model but has none loaded is "not loaded",
 * never "no model": the model is there, it only is not running.
 */
function configuredModel(dashboard: Pick<Dashboard, 'models'>): string | null {
  const rows = dashboard.models.models;
  const fallback = dashboard.models.default_model;
  if (rows.some((row) => row.key === fallback)) return fallback;
  return rows[0]?.key ?? null;
}

function shown(dashboard: Pick<Dashboard, 'models'>, key: string): { readonly key: string; readonly name: string } {
  const row = dashboard.models.models.find((candidate) => candidate.key === key);
  const name = row?.display_name ?? '';
  return { key, name: name === '' ? key : name };
}

/** How far a model that loads has come, in percent, from the daemon's own progress figures; `null`
 *  while it reports none. The state line of a page head and the strip of the running model read it. */
export function loadingPercent(status: Status): number | null {
  const progress = status.startup?.progress ?? null;
  const done = progress?.vram_mib ?? null;
  const expected = progress?.expected_mib ?? null;
  if (done === null || expected === null || expected <= 0) return null;
  return Math.min(100, Math.max(0, Math.round((done / expected) * 100)));
}

function kindOf(status: Status): LiveKind {
  const phase = status.transition?.phase ?? 'idle';
  const startup = status.startup?.state ?? status.approval.startup?.state ?? null;
  const hibernation = status.hibernation.state;
  if (isLent(status)) return 'lent';
  if (status.state === 'crashed' || phase === 'failed' || startup === 'failed' || startup === 'unavailable') return 'failed';
  if (status.recovery !== null && status.state !== 'running') return 'failed';
  // The stop of a switch is the first part of loading the model it asked for.
  const switching = status.transition?.state === 'running' && (status.transition.requested_model ?? status.model) !== status.model;
  if (phase === 'stopping' || phase === 'saving_cache' || phase === 'releasing_gpu') return switching ? 'loading' : 'stopping';
  if (hibernation === 'sleeping' || hibernation === 'saving') return 'sleeping';
  if (startup === 'restoring_cache' || phase === 'restoring_cache') return 'restoring';
  if (startup === 'starting' || startup === 'main_loop' || phase === 'spawning' || phase === 'loading') return 'loading';
  if (status.state === 'running') return 'ready';
  return 'stopped';
}

/**
 * Whether the running model holds memory on the card. The board names it where it can; under WDDM
 * (Windows) it names the model's process and no memory of it; the daemon then attributes the share
 * its load took (`model_share_mib`), and without one bounds that holding by the card's use less the screen reserve (`launcher::fit::board_holding`). Its budget is the free
 * memory plus that holding, so the budget above what is free is the model's share.
 */
export function modelOnGpu(dashboard: Pick<Dashboard, 'gpu' | 'fit_machine'>): boolean {
  const gpu = dashboard.gpu;
  if (gpu === null) return false;
  if (gpu.model_memory_mib !== null) return gpu.model_memory_mib > 0;
  if (gpu.model_share_mib !== null) return gpu.model_share_mib > 0;
  const budget = dashboard.fit_machine?.gpu_budget_mib ?? null;
  return gpu.model_pid !== null && budget !== null && gpu.memory_free_mib !== null && budget > gpu.memory_free_mib;
}

/** The facts after the state's name; a standing pause of model loading comes first. */
function detailsOf(kind: LiveKind, dashboard: LiveDashboard): readonly Detail[] {
  const facts = factsOf(kind, dashboard);
  return dashboard.status.model_loading_paused ? [{ key: 'live.paused' }, ...facts] : facts;
}

/** Where the model runs, how far it is, who has the GPU, why it stopped. */
function factsOf(kind: LiveKind, dashboard: LiveDashboard): readonly Detail[] {
  const status = dashboard.status;
  switch (kind) {
    case 'ready': {
      const onGpu = modelOnGpu(dashboard);
      const port = status.port;
      return [
        ...(onGpu ? [{ key: 'live.gpu' } as const] : []),
        ...(port === null ? [] : [{ key: 'live.port', values: { port } } as const]),
      ];
    }
    case 'loading': {
      const percent = loadingPercent(status);
      return percent === null ? [] : [{ key: 'live.percent', values: { percent } }];
    }
    case 'sleeping':
      // A model whose conversation was not kept (an engine that reloads cold, a save it refused) is
      // never called one whose memory was saved.
      // While loads are paused no request wakes it: the pause is the fact.
      if (status.hibernation.state !== 'sleeping' || status.model_loading_paused) return [];
      return [{ key: status.hibernation.conversation_kept ? 'live.cacheSaved' : 'live.reloadsCold' }];
    case 'lent': {
      const holder = status.lease.holders[0]?.holder ?? '';
      return holder === '' ? [] : [{ key: 'live.holder', values: { holder } }];
    }
    case 'failed':
      return status.recovery?.cause === 'start_failure'
        ? [{ key: 'live.startFailed' }]
        : [{ key: 'live.unexpectedExit' }];
    case 'stopped':
      return status.last_event === 'model_stopped' && !status.model_loading_paused ? [{ key: 'live.onPurpose' }] : [];
    default:
      return [];
  }
}

/**
 * The product alone says the setup is not done: the catalog file is not there, or it holds no model.
 * No daemon runs then (it cannot load such a catalog; the setup starts it with the first model), so
 * the window says "not set up" and not "not answering" (`liveStateOf`, `bannerOf`, the wizard).
 */
export function setupPending(product: ProductSnapshot | null): boolean {
  return product !== null && (product.catalog_state.state === 'missing' || !product.catalog.configured);
}

function isSetUp(dashboard: Pick<Dashboard, 'models'>, product: ProductSnapshot | null): boolean {
  if (setupPending(product)) return false;
  return dashboard.models.models.length > 0;
}

function of(kind: LiveKind, model: LiveState['model'] = null, details: readonly Detail[] = [], label: MessageKey = LABEL[kind], lent: Lent | null = null): LiveState {
  return { kind, glyph: GLYPH[kind], label, model, lent, details };
}

/** The distinct names of the borrowers, in the order they asked, and whether the daemon's model is loaded. */
function lentOf(status: Status): Lent {
  const to = [...new Set(status.lease.holders.map((holder) => holder.holder).filter((holder) => holder !== ''))];
  const loaded = status.model !== null && status.model !== '';
  const restores = status.lease.restores !== null && status.lease.restores !== '';
  return { to, modelLoaded: loaded || restores };
}

/** The state of the app as the sidebar and the announcements tell it. */
export function liveStateOf(input: {
  readonly connection: Connection;
  readonly dashboard: LiveDashboard | null;
  readonly product: ProductSnapshot | null;
  /** The person stopped the daemon from this window: its absence reads "stopped", not "not answering". */
  readonly stoppedByUser?: boolean;
}): LiveState {
  const { connection, dashboard, product } = input;
  const key = dashboard === null ? null : modelKey(dashboard.status);
  const model = dashboard === null || key === null ? null : shown(dashboard, key);
  // no daemon and nothing to start it on: the setup is next, the service is not missed
  if (connection === 'gone') {
    if (setupPending(product)) return of('none');
    return input.stoppedByUser === true ? of('gone', model, [], 'state.stopped') : of('gone', model);
  }
  if (dashboard === null) return of('connecting');
  if (connection === 'lost') return of('reconnecting', model);
  const kind = kindOf(dashboard.status);
  const resolved = kind === 'stopped' && !isSetUp(dashboard, product) ? 'none' : kind;
  // Set up, nothing loaded and nothing remembered: the state is still about a model, the one a
  // start would load. It is "not loaded"; a model that the owner stopped on purpose is "stopped".
  // A remembered model the catalog no longer has is not what a start would load.
  const known = model !== null && dashboard.models.models.some((row) => row.key === model.key);
  const idleKey = resolved === 'stopped' && !known ? configuredModel(dashboard) : null;
  if (idleKey !== null) {
    const label = dashboard.status.last_event === 'model_stopped' ? LABEL.stopped : 'state.notLoaded';
    return of('stopped', shown(dashboard, idleKey), detailsOf('stopped', dashboard), label);
  }
  const lent = resolved === 'lent' ? lentOf(dashboard.status) : null;
  return of(resolved, resolved === 'none' ? null : model, detailsOf(resolved, dashboard), LABEL[resolved], lent);
}

/** The words of a live state: the model's name (or what stands in for it), the state, the facts. */
export function describeLive(live: LiveState, i18n: I18n): { readonly name: string; readonly state: string; readonly detail: string } {
  const state = i18n.dynamic(live.label);
  if (borrowerHoldsGpu(live)) {
    // The card is the borrower's and none of the daemon's models is on it: the card says who has the
    // GPU and, apart, which model was last asked for and is not loaded. Never a model as the name.
    return { name: lentTitle(live, i18n), state, detail: lastRequestedLine(live, i18n) ?? state };
  }
  const name =
    live.model?.name ?? (live.kind === 'gone' || live.kind === 'connecting' || live.kind === 'reconnecting' ? i18n.t('live.service') : i18n.t('state.none'));
  const facts = live.details.map((detail) => i18n.dynamic(detail.key, detail.values));
  return { name, state, detail: [state, ...facts].join(` ${MIDDLE_DOT} `) };
}

/** "GPU lent to voice-agent": the title of a lease whose borrower has the card. Without a name, "GPU lent". */
export function lentTitle(live: LiveState, i18n: I18n): string {
  const to = live.lent?.to ?? [];
  return to.length === 0 ? i18n.t('state.lent') : i18n.t('live.lentTitle', { holder: i18n.format.list(to) });
}

/** "Last requested: Aster 35B-A3B · not loaded", or `null` when the daemon was asked for no model. */
export function lastRequestedLine(live: LiveState, i18n: I18n): string | null {
  return live.model === null ? null : i18n.t('live.lastRequested', { model: live.model.name });
}

/** Where the banner is drawn: in the wizard, and whether a daemon has answered in this window (a dashboard is held). */
export interface WizardBanner {
  readonly inWizard: boolean;
  readonly heard: boolean;
  /** The person stopped the daemon from this window: its absence is what they asked for. */
  readonly stoppedByUser?: boolean;
}

const NOT_IN_WIZARD: WizardBanner = { inWizard: false, heard: false };

/**
 * Which banner the window shows over its screens: the daemon not answering, or answering late. None
 * while the setup is pending (`setupPending`: no catalog file, or a catalog with no model): no daemon
 * runs then by design, the core starts the first one with the first model, so there is no contact to
 * have lost.
 */
export function bannerOf(connection: Connection, product: ProductSnapshot | null = null, wizard: WizardBanner = NOT_IN_WIZARD): 'gone' | 'lost' | null {
  if (setupPending(product)) return null;
  // The wizard starts the daemon itself, at its loading step, with the first model; until a daemon
  // has answered in this window, one that is not there is not a fault, whatever the step (the
  // memory step has its model row already). One that answered and then went (a crash while the
  // model loads) is said, and so is one that went quiet.
  if (wizard.inWizard && !wizard.heard && connection === 'gone') return null;
  // A daemon the person stopped is gone on purpose: the screens say so calmly (the gone card's
  // "stopped" words), and a "does not answer" strip above them would call it a fault.
  if (wizard.stoppedByUser === true && connection === 'gone') return null;
  return connection === 'gone' || connection === 'lost' ? connection : null;
}
