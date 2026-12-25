// The window's one store. The shell pushes events; this folds each into a small state and keeps
// only the newest snapshot of everything (a dashboard that arrives while the page has not drawn
// the last one replaces it, nothing queues). Components read slices of it through
// `useSyncExternalStore`; there is no query library and nothing polls from the page.
import type { ToastKind } from '../components/ui/Toast';
import type { IbApi } from '../api';
import type {
  AppUpdate,
  ConnectionState,
  Dashboard,
  DashboardUpdate,
  IbEvent,
  JobSnapshot,
  Notice,
  ProductSnapshot,
  UiPrefs,
  WindowState,
} from '../api';
import type { MessageKey } from '../i18n';
import type { PreflightFacts } from '../api/preflight';
import { DownloadResultSchema, type AddedRow } from '../api/huggingface';
import { shared } from '../lib/share';
import { completed } from '../api/dashboardList';
import { liveStateOf, type LiveKind } from './liveState';
import { withSteadyFits } from './steadyFit';

/** The live states in which a model is on its way up: the moment the daemon serves its list without verdicts. */
const LOADING: readonly LiveKind[] = ['loading', 'restoring'];
import { missingValues } from './toastWords';

/** What the window knows about the daemon: the shell's word, or nothing yet. */
export type Connection = ConnectionState | 'unknown';

/** Values a toast's words are filled with: model names, sources. Never a secret. */
export type ToastValues = Readonly<Record<string, string | number>>;

/** A toast as the store describes it: keys, not words, so that the language can change under it. */
export interface ToastEntry {
  readonly id: string;
  readonly kind: ToastKind;
  readonly title: MessageKey;
  readonly description?: MessageKey;
  readonly values?: ToastValues;
  /**
   * The one thing a toast offers to do; the toast region words it and runs it. `openModel` opens the
   * model of `modelKey`: the end of a download that added a row, told to a person who is not looking
   * at the panel that asked for it.
   */
  readonly action?: 'openLogs' | 'whyCrash' | 'openModel' | 'openEngines';
  /**
   * A refusal of an action that changed nothing leaves after the normal hold, whatever its kind: what
   * it says is about the moment it was refused, not a state to deal with.
   */
  readonly passes?: boolean;
  /** The catalog key an `openModel` toast is about: the toast's words name the model, this opens it. */
  readonly modelKey?: string;
  /**
   * The figures of a start's memory warning, worded when the toast is drawn, in the window's language
   * then: a toast raised in German stays readable after a switch to English.
   */
  readonly preflight?: { readonly facts: PreflightFacts; readonly model: string };
}

export interface Announcement {
  /** Counts up, so that the same words said twice are heard twice. */
  readonly seq: number;
  readonly text: string;
}

export interface AppState {
  readonly dashboard: Dashboard | null;
  /**
   * The dashboard as the shell served it: `dashboard` before a verdict carried through a model's load
   * was put back on its rows (`steadyFit.ts`), and the same object when none was. An event without
   * its model list is completed with the list of this one, so that a carried verdict ends with the
   * load and does not outlive it.
   */
  readonly served: Dashboard | null;
  readonly product: ProductSnapshot | null;
  readonly connection: Connection;
  readonly window: WindowState;
  /** `null` until the preferences have been read: the window does not draw before that. */
  readonly prefs: UiPrefs | null;
  /**
   * The language `auto` follows in this session, as the shell reads the session's locale for the tray;
   * `null` where no shell said it, and the window then reads the webview's `navigator.languages`.
   */
  readonly sessionLanguage: 'en' | 'de' | null;
  /** Newest first. */
  readonly toasts: readonly ToastEntry[];
  /**
   * Seconds a quit has been stopping the daemon, or `null` when none is running, and whether the
   * stop has a model's memory to save (the shell reads that from the dashboard and the backend's
   * capabilities; a shell that does not say is a plain stop).
   */
  readonly quit: { readonly elapsedS: number; readonly savesState: boolean } | null;
  /** A Quit would end the setup that runs: the question the window asks first (`QuitAskDialog`). */
  readonly quitAsk: { readonly label: string; readonly downloadedBytes: number; readonly totalBytes: number | null } | null;
  readonly polite: Announcement;
  readonly assertive: Announcement;
  /** Sources of payloads that did not parse; each is told to the person once. */
  readonly unreadable: readonly string[];
  readonly toastCount: number;
  /** The owner stopped the daemon on purpose (the shell said so); false again once it answers. */
  readonly daemonStopped: boolean;
  /** Jobs a mounted panel follows and tells in place (`watch-job`), so that the window does not tell them again. */
  readonly watched: readonly string[];
  /**
   * Download jobs whose "the row was added" this page has told (F9). A job is told once: the jobs a
   * page read in its first snapshot finished before it existed, and the window says nothing about
   * them — the same rule the core keeps for a notice, kept here for the one fact that arrives as a
   * snapshot and not as a notice.
   */
  readonly toldDownloads: readonly string[];
  /** The crash folder the window's one crash dialog is reading, or `null` while none is open. */
  readonly crash: string | null;
  /** What is known of a newer version of the app; `null` until it is read, and to have it read again (`AppUpdateLayer`). */
  readonly appUpdate: AppUpdate | null;
  /** The dialog of the app update is open. */
  readonly appUpdateOpen: boolean;
}

/**
 * What the window uses when the shell cannot give the preferences: everything automatic. The setup
 * counts as done, so that a window that cannot read its settings does not send anyone to a wizard
 * whose answer it could not keep.
 */
export const DEFAULT_PREFS: UiPrefs = {
  language: 'auto',
  theme: 'system',
  contrast: 'normal',
  mode: 'simple',
  models_view: 'cards',
  models_sort: 'recommended',
  ui_size: 'standard',
  reduced_motion: false,
  wizard_done: true,
  energy_price: null,
  energy_currency: 'EUR',
};

export const INITIAL_STATE: AppState = {
  dashboard: null,
  served: null,
  product: null,
  connection: 'unknown',
  window: { visible: true, focused: true },
  prefs: null,
  sessionLanguage: null,
  toasts: [],
  quit: null,
  quitAsk: null,
  polite: { seq: 0, text: '' },
  assertive: { seq: 0, text: '' },
  unreadable: [],
  toastCount: 0,
  daemonStopped: false,
  watched: [],
  toldDownloads: [],
  crash: null,
  appUpdate: null,
  appUpdateOpen: false,
};

/** At most this many toasts are kept; the oldest go first. */
export const MAX_KEPT_TOASTS = 6;

/** What the page itself decides, next to what the shell pushes. */
export type LocalAction =
  | { readonly kind: 'prefs'; readonly prefs: UiPrefs }
  /** The language `auto` follows in this session, as the shell read it (`IbApi.prefs.session`). */
  | { readonly kind: 'session-language'; readonly language: 'en' | 'de' }
  | { readonly kind: 'dismiss'; readonly id: string }
  | { readonly kind: 'announce'; readonly politeness: 'polite' | 'assertive'; readonly text: string }
  | { readonly kind: 'toast'; readonly toast: Omit<ToastEntry, 'id'> }
  /** A panel follows this job and says how it ended in place: the store tells nobody about it. */
  | { readonly kind: 'watch-job'; readonly id: string }
  | { readonly kind: 'unwatch-job'; readonly id: string }
  /** Opens the window's one crash dialog on the crash folder `path` (a toast, a card, an event row). */
  | { readonly kind: 'show-crash'; readonly path: string }
  /** Closes it. */
  | { readonly kind: 'hide-crash' }
  | { readonly kind: 'app-update'; readonly facts: AppUpdate | null }
  | { readonly kind: 'show-app-update'; readonly open: boolean }
  /** The question before a Quit that would end a setup is answered "keep setting up". */
  | { readonly kind: 'quit-ask-done' };

export type Action = IbEvent | LocalAction;

/** Whether two toasts say the same thing: the same kind, title, body and values, so the same words in any language. */
function sameToast(left: Omit<ToastEntry, 'id'>, right: Omit<ToastEntry, 'id'>): boolean {
  const a = left.values ?? {};
  const b = right.values ?? {};
  const names = Object.keys(a);
  return (
    left.kind === right.kind &&
    left.title === right.title &&
    left.description === right.description &&
    left.action === right.action &&
    left.modelKey === right.modelKey &&
    names.length === Object.keys(b).length &&
    names.every((name) => a[name] === b[name])
  );
}

/**
 * The newest toast goes on top. One that says what a toast already shown says replaces it instead
 * of standing beside it (two presses on a button that was refused twice are one message).
 */
function addToast(state: AppState, toast: Omit<ToastEntry, 'id'>): AppState {
  const count = state.toastCount + 1;
  const entry: ToastEntry = { ...toast, id: `toast-${String(count)}` };
  const others = state.toasts.filter((shown) => !sameToast(shown, toast));
  return { ...state, toasts: [entry, ...others].slice(0, MAX_KEPT_TOASTS), toastCount: count };
}

/** The toast a notice of the shell becomes, or `null` when the page already says it elsewhere. */
export function toastOf(notice: Notice): Omit<ToastEntry, 'id'> | null {
  switch (notice.kind) {
    // The one toast that can ask why: the folder the daemon named holds the lines the backend wrote.
    // Whether the offer can be taken (a folder exists, this shell reads them) is decided where the
    // toast is drawn, next to the dashboard (`app/crashGate.ts`).
    case 'model_stopped_from_outside':
      return { kind: 'warn', title: 'notice.modelStoppedFromOutside', values: { model: notice.model }, action: 'whyCrash' };
    case 'model_reloaded':
      return { kind: 'good', title: 'notice.modelReloaded', values: { model: notice.model } };
    case 'resume_gave_up':
      return { kind: 'warn', title: 'notice.resumeGaveUp', values: { model: notice.model } };
    case 'load_refused_by_pause':
      return notice.client === undefined
        ? { kind: 'warn', title: 'notice.loadRefused', description: 'notice.loadRefusedUnnamed' }
        : { kind: 'warn', title: 'notice.loadRefused', description: 'notice.loadRefusedBody', values: { client: notice.client } };
    case 'daemon_stopped_by_user':
      return { kind: 'neutral', title: 'notice.daemonStoppedByUser' };
    // The words of the library (which can hold the catalog's path) are not part of the notice.
    case 'download_not_added':
      return { kind: 'warn', title: 'hf.unadded.title', description: 'hf.unadded.body', values: { file: notice.file } };
    case 'prefs_restored':
      return { kind: 'warn', title: 'notice.prefsRestored', description: 'notice.prefsRestoredBody' };
    case 'token_regenerated':
      return { kind: 'good', title: 'notice.tokenRegenerated', description: 'notice.tokenRegeneratedBody' };
    case 'app_update_available':
      return { kind: 'neutral', title: 'appUpdate.title', values: { version: notice.version } };
    // The banner and the live card say the daemon is gone, a failed poll is a status, and a first
    // daemon that did not start is said by the setup (its wait runs out in plain words).
    case 'daemon_gone':
    case 'poll_failed':
    case 'daemon_start_failed':
      return null;
  }
}

/**
 * The row a finished download wrote into the catalog, read of the job's own result
 * (`DownloadResult::added` of `product::service::hf`): its key and the name it gave it. `null` for
 * every other job, for one that did not succeed, and for one that left its file without a row (that
 * end is the core's `download_not_added` notice, which brings its own toast).
 */
export function addedRowOf(job: JobSnapshot): AddedRow | null {
  if (job.status !== 'succeeded') return null;
  const parsed = DownloadResultSchema.safeParse(job.result);
  return parsed.success ? parsed.data.added : null;
}

/**
 * The product snapshot, and the toast a download that added its row brings with it when no panel is
 * looking at it. A panel that follows the job says how it ended in place (`watched`), and the window
 * keeps quiet, as it does for the notice of a row that was not written. The toast names the model
 * and offers "Open", which is where the person was on their way: the model's own page.
 */
function tellAddedModel(state: AppState, snapshot: ProductSnapshot): AppState {
  const first = state.product === null;
  const told = new Set(state.toldDownloads);
  // What did not change stays the object the page holds (`lib/share.ts`): a download's progress
  // does not make the catalog, the runtimes or the hardware new.
  let next: AppState = { ...state, product: shared(state.product, snapshot) };
  for (const job of snapshot.jobs) {
    const added = addedRowOf(job);
    if (added === null || told.has(job.id)) continue;
    told.add(job.id);
    if (first || state.watched.includes(job.id)) continue;
    next = addToast(next, {
      kind: 'good',
      title: 'models.added',
      values: { model: added.name === '' ? added.key : added.name },
      action: 'openModel',
      modelKey: added.key,
    });
  }
  if (told.size !== state.toldDownloads.length) return { ...next, toldDownloads: [...told] };
  return next.product === state.product && next.toasts === state.toasts ? state : next;
}

function isNewer(next: Pick<DashboardUpdate, 'sampled_at_ms'>, current: Dashboard | null): boolean {
  const before = current?.sampled_at_ms ?? null;
  const after = next.sampled_at_ms;
  // An answer that overtook another is older by moments; one older by more is the clock set back,
  // and the figures would stand still until it caught up.
  return before === null || after === null || after >= before || before - after > 60_000;
}

function say(state: AppState, politeness: 'polite' | 'assertive', text: string): AppState {
  const old = state[politeness];
  return { ...state, [politeness]: { seq: old.seq + 1, text } };
}

/**
 * The state with the dashboard the shell sent last. Every event is a tree parsed anew, so the
 * parts that did not change are put back as the objects the page already holds (`lib/share.ts`): a
 * tick that moves the GPU's figures leaves the model list, the status and the rest the same objects,
 * and what reads only those does not render. A dashboard that holds what the page holds changes nothing.
 */
function heardDashboard(state: AppState, arrived: Dashboard): AppState {
  // A row served without a verdict for a moment (a model loading) keeps its last one.
  const loading = LOADING.includes(liveStateOf({ connection: state.connection, dashboard: arrived, product: state.product }).kind);
  const steadied = withSteadyFits(arrived, state.dashboard, loading);
  const dashboard = shared(state.dashboard, steadied);
  // Without a carried verdict what is shown is what was served; the served list is kept apart only while it differs.
  const served = steadied === arrived ? dashboard : shared(state.served, arrived);
  const connection = state.connection === 'unknown' ? 'connected' : state.connection;
  if (dashboard === state.dashboard && served === state.served && connection === state.connection) return state;
  return { ...state, dashboard, served, connection };
}

/** What a notice changes besides its toast: a newer version of the app has what is known of it read again. */
function heardNotice(state: AppState, notice: Notice): AppState {
  if (notice.kind === 'daemon_stopped_by_user') return { ...state, daemonStopped: true };
  if (notice.kind === 'app_update_available') return { ...state, appUpdate: null };
  return state;
}

/** The state after `action`. Pure: the same state and action are always the same result. */
export function reduce(state: AppState, action: Action): AppState {
  switch (action.kind) {
    case 'dashboard': {
      // An older sample that arrives late is dropped; the newest one is all the page keeps.
      if (!isNewer(action.dashboard, state.dashboard)) return state;
      // An event without its model list holds the list the page was served. One that names a list the
      // page does not hold is not applied: `createStore` asks for the whole document, which is.
      const whole = completed(state.served, action.dashboard);
      return whole === null ? state : heardDashboard(state, whole);
    }
    case 'product':
      return tellAddedModel(state, action.snapshot);
    case 'product-jobs':
      return state.product === null ? state : tellAddedModel(state, { ...state.product, jobs: [...action.jobs] });
    case 'connection':
      return { ...state, connection: action.state, daemonStopped: action.state === 'connected' ? false : state.daemonStopped };
    case 'window':
      return { ...state, window: action.state };
    case 'notice': {
      // A panel that follows the download says in place how it ended; the core tells each job once.
      if (action.notice.kind === 'download_not_added' && state.watched.includes(action.notice.job)) return state;
      const toast = toastOf(action.notice);
      const next = heardNotice(state, action.notice);
      return toast === null ? next : addToast(next, toast);
    }
    case 'quit-progress':
      return { ...state, quit: { elapsedS: action.elapsedS, savesState: action.savesState ?? false }, quitAsk: null };
    case 'quit-ask':
      return { ...state, quitAsk: { label: action.label, downloadedBytes: action.downloadedBytes, totalBytes: action.totalBytes } };
    case 'quit-ask-done':
      return { ...state, quitAsk: null };
    case 'invalid':
      // One toast per source, whatever its detail: the detail is key names for the log, not for a person.
      if (state.unreadable.includes(action.source)) return state;
      return addToast(
        { ...state, unreadable: [...state.unreadable, action.source] },
        { kind: 'warn', title: 'notice.unreadable', description: 'notice.unreadableBody', values: { source: action.source } },
      );
    case 'prefs':
      return { ...state, prefs: action.prefs };
    case 'session-language':
      return state.sessionLanguage === action.language ? state : { ...state, sessionLanguage: action.language };
    case 'dismiss':
      return { ...state, toasts: state.toasts.filter((toast) => toast.id !== action.id) };
    case 'announce':
      return say(state, action.politeness, action.text);
    case 'toast':
      return addToast(state, action.toast);
    case 'watch-job':
      return state.watched.includes(action.id) ? state : { ...state, watched: [...state.watched, action.id] };
    case 'unwatch-job':
      return state.watched.includes(action.id) ? { ...state, watched: state.watched.filter((id) => id !== action.id) } : state;
    case 'show-crash':
      // The window has one crash dialog: the same folder asked for twice is the same state, so a
      // second "Why?" (the toast and the card asking at once) redraws nothing.
      return state.crash === action.path ? state : { ...state, crash: action.path };
    case 'hide-crash':
      return state.crash === null ? state : { ...state, crash: null };
    case 'app-update':
      return { ...state, appUpdate: action.facts };
    case 'show-app-update':
      return state.appUpdateOpen === action.open ? state : { ...state, appUpdateOpen: action.open };
  }
}

/**
 * Whether `action` is a dashboard the page cannot apply: newer than the one it holds, without a
 * model list, and naming a list the page does not hold (the page is new, or missed the event that
 * carried the list, or could not read it). The page then asks the shell for the whole document.
 */
export function needsTheWholeDashboard(state: AppState, action: Action): boolean {
  return action.kind === 'dashboard' && isNewer(action.dashboard, state.dashboard) && completed(state.served, action.dashboard) === null;
}

export interface AppStore {
  readonly getState: () => AppState;
  readonly subscribe: (listener: () => void) => () => void;
  readonly dispatch: (action: Action) => void;
  /** Subscribes to the shell and reads what is already there; returns the function that stops it. */
  readonly start: () => () => void;
  /** Changes some preferences: the window applies them at once and asks the shell to keep them. */
  readonly setPrefs: (change: Partial<UiPrefs>) => Promise<void>;
}

/** The store over `api`. Nothing runs until `start`. */
export function createStore(api: IbApi, initial: AppState = INITIAL_STATE): AppStore {
  let state = initial;
  const listeners = new Set<() => void>();
  // The whole document is asked for once at a time: the events that arrive while the answer is out
  // are the same question, and a refused read is asked again with the next event that needs it.
  let asking = false;
  const askForTheWholeDashboard = (): void => {
    if (asking) return;
    asking = true;
    api
      .dashboard()
      .then((dashboard) => {
        dispatch({ kind: 'dashboard', dashboard });
      })
      .catch(() => undefined)
      .finally(() => {
        asking = false;
      });
  };
  const dispatch = (action: Action): void => {
    if (needsTheWholeDashboard(state, action)) askForTheWholeDashboard();
    const next = reduce(state, action);
    if (next === state) return;
    // A toast that was given too few values is a bug of whoever raised it: say so where it is raised.
    const raised = next.toastCount > state.toastCount ? next.toasts[0] : undefined;
    if (import.meta.env.DEV && raised !== undefined && missingValues(raised).length > 0) {
      console.error(`A toast was given too few values and is not shown whole: ${missingValues(raised).join(', ')}`);
    }
    state = next;
    for (const listener of [...listeners]) listener();
  };
  return {
    getState: () => state,
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    dispatch,
    start() {
      const stop = api.subscribe(dispatch);
      let stopped = false;
      // The shell pushes within a second; what is already there is read at once. A daemon that
      // is gone answers neither, and the connection event says so.
      void api
        .productSnapshot()
        .then((snapshot) => {
          if (!stopped) dispatch({ kind: 'product', snapshot });
        })
        .catch(() => undefined);
      void api
        .dashboard()
        .then((dashboard) => {
          if (!stopped) dispatch({ kind: 'dashboard', dashboard });
        })
        .catch(() => undefined);
      // The session's language is read beside the preferences and given first, so the window paints
      // once, in the language the tray speaks; a shell that cannot say leaves it to the webview's.
      const session = api.prefs.session?.().catch(() => null) ?? Promise.resolve(null);
      void Promise.all([api.prefs.get().catch(() => null), session]).then(([prefs, language]) => {
        if (stopped) return;
        if (language !== null) dispatch({ kind: 'session-language', language });
        if (state.prefs !== null) return;
        if (prefs !== null) {
          dispatch({ kind: 'prefs', prefs });
          return;
        }
        dispatch({ kind: 'prefs', prefs: DEFAULT_PREFS });
        dispatch({ kind: 'toast', toast: { kind: 'warn', title: 'notice.prefsRestored', description: 'notice.prefsRestoredBody' } });
      });
      return () => {
        stopped = true;
        stop();
      };
    },
    async setPrefs(change) {
      const current = state.prefs;
      if (current === null) return;
      const next: UiPrefs = { ...current, ...change };
      dispatch({ kind: 'prefs', prefs: next });
      try {
        await api.prefs.set(next);
      } catch {
        dispatch({ kind: 'toast', toast: { kind: 'warn', title: 'notice.prefsNotSaved', description: 'notice.prefsNotSavedBody' } });
      }
    },
  };
}
