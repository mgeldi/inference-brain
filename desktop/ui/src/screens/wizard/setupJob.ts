// What the recommendation step does with the driver job of the one-button setup: which of its
// views it shows, the rows of the progress card and their words, whether a cancel asks first, and
// where the wizard goes when the chain has ended. Pure: no React. The chain runs in the shell and the job
// is read from the product snapshot (`jobs`, `setup` of the driver); the window computes no progress of its
// own, it words the parts' states.
import type { JobId, JobSnapshot, Pair, ProductSnapshot } from '../../api';
import { SETUP_PARTS, type FailId, type PartState, type SetupPartId, type SetupProgress } from '../../api/pairs';
import type { GlyphName } from '../../components/state/glyphs';
import { NBSP, type I18n } from '../../i18n';
import { faultOf } from '../engines/faults';
import { bytesText } from '../models/words';
import { backendName } from './engineWords';
import { choicesOf, engineGroupsOf } from './pairs';
import type { Transfer } from './transfer';

/** A driver job: a job that carries the progress of a setup. */
export type Driver = JobSnapshot & { readonly setup: SetupProgress };

/**
 * What the wizard remembers of the setups of this window, across its steps: the job this window started
 * (so that a failure is shown to the person who started it), and the job whose failure or end the person
 * has dealt with (so that Back does not bring it up again).
 */
export interface SetupMemory {
  readonly tracked: JobId | null;
  readonly dismissed: JobId | null;
}

export const NO_SETUP: SetupMemory = { tracked: null, dismissed: null };

/** The views of the step: the choice, the chain running, a part failed or the chain was cancelled, and the end. */
export type SetupView =
  | { readonly kind: 'choose' }
  | { readonly kind: 'running' | 'failed' | 'cancelled' | 'done'; readonly job: Driver; readonly setup: SetupProgress };

function isDriver(job: JobSnapshot): job is Driver {
  return job.setup !== null;
}

const isOpen = (job: JobSnapshot): boolean => job.status === 'queued' || job.status === 'running';

/** The drivers of the snapshot, newest first (the order the service lists its jobs in). */
export function driversOf(jobs: readonly JobSnapshot[]): readonly Driver[] {
  return jobs.filter(isDriver);
}

/**
 * The view of the step. A chain that runs is shown whoever started it (a window that was closed and opened
 * again, a second window). One that ended is shown to the window that started it; a window that opens after
 * a failure shows that, until the person moves on from it. Anything else is the choice.
 */
export function setupViewOf(jobs: readonly JobSnapshot[], memory: SetupMemory): SetupView {
  const drivers = driversOf(jobs);
  const running = drivers.find(isOpen);
  if (running !== undefined) return { kind: 'running', job: running, setup: running.setup };
  const tracked = memory.tracked === null ? undefined : drivers.find((job) => job.id === memory.tracked);
  const ended = tracked ?? drivers.find((job) => job.status === 'failed' && job.id !== memory.dismissed);
  switch (ended?.status) {
    case 'failed':
      return { kind: 'failed', job: ended, setup: ended.setup };
    case 'cancelled':
      return { kind: 'cancelled', job: ended, setup: ended.setup };
    case 'succeeded':
      return { kind: 'done', job: ended, setup: ended.setup };
    default:
      return { kind: 'choose' };
  }
}

/** What the setup says to `resumeStep`: a chain runs or the last one failed. */
export type SetupFact = 'active' | 'failed' | null;

export function setupFactOf(jobs: readonly JobSnapshot[]): SetupFact {
  const newest = driversOf(jobs)[0];
  if (newest === undefined) return null;
  if (isOpen(newest)) return 'active';
  return newest.status === 'failed' ? 'failed' : null;
}

// --- the request of a try again ---------------------------------------------------------------------

/** The pair of the lists that a setup was about: the list the person chooses from may have moved since. */
export function pairOfSetup(product: Pick<ProductSnapshot, 'pairs'>, setup: SetupProgress): Pair | null {
  // Every pair the step offers, "More engines" included: a setup of one of those is retried and named too.
  for (const list of product.pairs.lists) {
    for (const pair of [...choicesOf(list), ...engineGroupsOf(list).flatMap((group) => group.pairs)]) {
      if (pair.id === setup.pair) return pair;
    }
  }
  return null;
}

// --- where it goes after the end ---------------------------------------------------------------------------

/** What follows a chain that ended well: the loading step with the model, or the view that says nothing was started. */
export type After = { readonly step: 'load'; readonly key: string } | { readonly step: 'stay' };

export function afterSuccess(setup: SetupProgress): After {
  const parked = setup.start.state === 'skipped' && setup.start.because === 'another_model_runs';
  if (parked || setup.model_key === null) return { step: 'stay' };
  return { step: 'load', key: setup.model_key };
}

/** The part a failed chain stopped at, and what it failed for. */
export function failureOf(setup: SetupProgress): { readonly part: SetupPartId; readonly because: FailId } | null {
  for (const part of SETUP_PARTS) {
    const state = setup[part];
    if (state.state === 'failed') return { part, because: state.because };
  }
  return null;
}

/** Whether the failure is the memory check, which "Lower the memory" answers. */
export function lowerMemory(setup: SetupProgress): string | null {
  return failureOf(setup)?.because === 'memory_check' ? setup.model_key : null;
}

// --- a cancel that asks first --------------------------------------------------------------------------------

/** The stages of the model part in which a cancel scraps the staged file: while it comes down and while it is checked. */
const SCRAPPED_STAGES: readonly JobSnapshot['stage'][] = ['downloading', 'verifying'];

/**
 * The most a cancel would delete: the part of the model downloaded so far, or the whole file while it is
 * checked (the download's own cleanup removes the staged file in both stages), as long as the model part
 * runs and some bytes have arrived. `null` when a cancel needs no question (the engine's own cleanup runs,
 * and the start has nothing to delete).
 */
export function partialBytes(view: SetupView): number | null {
  if (view.kind !== 'running') return null;
  const { setup, job } = view;
  return setup.now === 'model' && setup.model.state === 'running' && SCRAPPED_STAGES.includes(job.stage) && job.downloaded_bytes > 0 ? job.downloaded_bytes : null;
}

// --- the rows --------------------------------------------------------------------------------------------------

export interface PartRow {
  readonly part: SetupPartId;
  readonly glyph: GlyphName;
  readonly name: string;
  readonly status: string;
  /**
   * What a screen reader is told when the part changes: the same words, except that a part that runs says
   * "Working" and not its counters, so that a moving byte count is not announced again and again.
   */
  readonly announce: string;
  /** A download in progress, as a percent for the bar and the arc. */
  readonly percent: number | null;
  /** The job's own words under a failure, in `fg-3`. */
  readonly words: string | null;
  /** How fast a download goes and the time left at that rate (`transfer.ts`), under its bar. */
  readonly pace: string | null;
  readonly state: PartState['state'];
}

/** `45.3 MB/s · about 25 min left`; the rate alone without a time left. */
export function paceWords(i18n: I18n, transfer: Transfer): string {
  const speed = i18n.format.bytes(transfer.bytesPerSecond);
  return transfer.secondsLeft === null
    ? i18n.t('wizard.recommend.progress.paceNoTotal', { speed })
    : i18n.t('wizard.recommend.progress.pace', { speed, left: i18n.format.duration(transfer.secondsLeft * 1000) });
}

const DOWNLOAD_STAGES = ['downloading'] as const;

/** `6.1 of 17.3 GB`: the unit once when both sides have it. */
function sizes(i18n: I18n, done: number, total: number): { readonly done: string; readonly total: string } {
  const doneText = bytesText(done, i18n);
  const totalText = bytesText(total, i18n);
  const unit = totalText.slice(totalText.lastIndexOf(NBSP));
  return { done: doneText.endsWith(unit) ? doneText.slice(0, doneText.length - unit.length) : doneText, total: totalText };
}

function runningWords(i18n: I18n, part: SetupPartId, job: JobSnapshot): { readonly status: string; readonly percent: number | null } {
  const { t } = i18n;
  if (part === 'start') return { status: t('wizard.recommend.progress.starting'), percent: null };
  const downloading = DOWNLOAD_STAGES.some((stage) => stage === job.stage);
  if (downloading && job.total_bytes !== null && job.total_bytes > 0) {
    const fraction = Math.min(1, job.downloaded_bytes / job.total_bytes);
    const shown = sizes(i18n, job.downloaded_bytes, job.total_bytes);
    return { status: t('wizard.recommend.progress.downloading', { ...shown, percent: i18n.format.percent(fraction) }), percent: Math.round(fraction * 100) };
  }
  switch (job.stage) {
    case 'verifying':
      // The files already here are read for their digest, with the bytes read so far.
      if (job.total_bytes !== null && job.total_bytes > 0 && job.downloaded_bytes > 0) {
        const fraction = Math.min(1, job.downloaded_bytes / job.total_bytes);
        const shown = sizes(i18n, job.downloaded_bytes, job.total_bytes);
        return { status: t('wizard.recommend.progress.checkingAmount', { ...shown, percent: i18n.format.percent(fraction) }), percent: Math.round(fraction * 100) };
      }
      return { status: t('wizard.recommend.progress.checking'), percent: null };
    case 'extracting':
    case 'installing':
      return { status: t(part === 'engine' ? 'wizard.recommend.progress.installing' : 'wizard.recommend.progress.adding'), percent: null };
    case 'building':
      // A tool compiles the engine on this PC: no bytes, no rate, no time left.
      return { status: t('wizard.recommend.progress.building'), percent: null };
    case 'validating':
      return { status: t(part === 'engine' ? 'wizard.recommend.progress.testing' : 'wizard.recommend.progress.checking'), percent: null };
    case 'publishing':
      return { status: t(part === 'engine' ? 'wizard.recommend.progress.installing' : 'wizard.recommend.progress.adding'), percent: null };
    case 'preparing':
      // A tool turns the downloaded files into what the engine reads: no bytes, no rate, no time left.
      return { status: t('wizard.recommend.progress.preparing'), percent: null };
    default:
      return { status: t('wizard.recommend.progress.working'), percent: null };
  }
}

/** The name of the engine for the rows: the pair's backend, else the engine registered at that version, else "Engine". */
export function engineNameOf(i18n: I18n, product: Pick<ProductSnapshot, 'pairs' | 'runtimes'>, setup: SetupProgress): string {
  const pair = pairOfSetup(product, setup);
  if (pair !== null) return backendName(i18n, pair.backend);
  const runtime = product.runtimes.find((registered) => registered.version === setup.engine_version);
  return runtime === undefined ? i18n.t('wizard.recommend.progress.part.engine') : backendName(i18n, runtime.backend);
}

interface Context {
  readonly i18n: I18n;
  readonly engine: string;
  readonly setup: SetupProgress;
  readonly job: JobSnapshot;
  /** The chain is over (failed or cancelled), so a part that never began says so. */
  readonly over: boolean;
  /** The rate of the download that runs now, when the window has seen enough of it. */
  readonly transfer: Transfer | null;
  /** The jobs of the snapshot: the install the chain ran is one of them, with the cause it ended for. */
  readonly jobs: readonly JobSnapshot[];
}

/** What a job that did not succeed says: its error, else its message (the words the chain keeps of it). */
const wordsOf = (job: JobSnapshot): string => (job.error ?? job.message).trim();

/**
 * The words of an engine that could not be installed, in the window's language. The chain keeps only the
 * English words of the install job it ran, so the driver's own are that text; the install job is still in
 * the snapshot with the cause it ended for (`error_code`, `found`, `wanted`), found by saying the same
 * words. A cause this build words (`engines/faults.ts`: a build that finds a tool missing, a driver too
 * old) is said from the catalog; any other job, or none, leaves the daemon's words as they are.
 */
function engineFaultWords({ i18n, job, jobs }: Context): string | null {
  const said = wordsOf(job);
  if (said === '') return null;
  for (const other of jobs) {
    if (other.id === job.id || other.status !== 'failed' || wordsOf(other) !== said) continue;
    const fault = faultOf(other);
    if (fault !== null) return i18n.dynamic(fault.key, fault.values);
  }
  return null;
}

function engineWords({ i18n, engine, setup }: Context, state: PartState): string | null {
  const version = setup.engine_version;
  const withVersion = version !== null && version !== '';
  if (state.state === 'done') {
    return withVersion ? i18n.t('wizard.recommend.progress.engineDone', { engine, version }) : i18n.t('wizard.recommend.progress.engineDoneNoVersion', { engine });
  }
  if (state.state === 'skipped' && state.because === 'already_installed') {
    return withVersion ? i18n.t('wizard.recommend.progress.engineHere', { engine, version }) : i18n.t('wizard.recommend.progress.engineHereNoVersion', { engine });
  }
  return null;
}

function modelWords({ i18n }: Context, state: PartState): string | null {
  if (state.state === 'done') return i18n.t('wizard.recommend.progress.modelDone');
  if (state.state !== 'skipped') return null;
  if (state.because === 'already_here') return i18n.t('wizard.recommend.progress.modelHere');
  return state.because === 'found_in_models_folder' ? i18n.t('wizard.recommend.progress.modelFound') : null;
}

function startWords({ i18n }: Context, state: PartState): string | null {
  if (state.state === 'done') return i18n.t('wizard.recommend.progress.startDone');
  return state.state === 'skipped' && state.because === 'another_model_runs' ? i18n.t('wizard.recommend.progress.anotherModel') : null;
}

const SETTLED: Readonly<Record<SetupPartId, (context: Context, state: PartState) => string | null>> = {
  engine: engineWords,
  model: modelWords,
  start: startWords,
};

function waitingWords({ i18n, over }: Context, part: SetupPartId): string {
  if (over) return i18n.t('wizard.recommend.progress.notStarted');
  // the engine is first: it waits for nothing, and its row reads "Working" for the moment before it begins
  if (part === 'engine') return i18n.t('wizard.recommend.progress.working');
  return i18n.t(part === 'start' ? 'wizard.recommend.progress.waitModel' : 'wizard.recommend.progress.waitEngine');
}

/** The glyph of a state: the check disc for what is done or was not needed, the turning ring for what runs. */
function glyphOf(state: PartState, percent: number | null): GlyphName {
  switch (state.state) {
    case 'done':
    case 'skipped':
      return 'ready';
    case 'running':
      return percent === null ? 'loading' : 'dl';
    case 'failed':
      return 'failed';
    case 'cancelled':
      return 'stopped';
    default:
      return 'none';
  }
}

function rowOf(context: Context, part: SetupPartId): PartRow {
  const { i18n, setup, job } = context;
  const state = setup[part];
  const name = i18n.t(`wizard.recommend.progress.part.${part}`);
  const running = state.state === 'running' ? runningWords(i18n, part, job) : { status: '', percent: null };
  let status: string;
  let words: string | null = null;
  switch (state.state) {
    case 'running':
      status = running.status;
      break;
    case 'failed':
      status = i18n.dynamic(`wizard.recommend.fail.${state.because}`);
      words = (part === 'engine' ? engineFaultWords(context) : null) ?? wordsOf(job);
      break;
    case 'cancelled':
      status = i18n.t('wizard.recommend.progress.cancelled');
      break;
    case 'waiting':
    case 'unknown':
      status = waitingWords(context, part);
      break;
    default:
      status = SETTLED[part](context, state) ?? i18n.t('wizard.recommend.progress.working');
  }
  const announce = state.state === 'running' ? i18n.t('wizard.recommend.progress.working') : status;
  const downloading = state.state === 'running' && running.percent !== null && job.stage === 'downloading';
  const pace = downloading && context.transfer !== null ? paceWords(i18n, context.transfer) : null;
  return { part, glyph: glyphOf(state, running.percent), name, status, announce, percent: running.percent, words: words === '' ? null : words, pace, state: state.state };
}

/** The key of the download that runs now, for `useTransfer`: a new job, part or stage starts its rate over. */
export function transferKeyOf(job: JobSnapshot, setup: SetupProgress): string | null {
  return isOpen(job) && job.stage === 'downloading' ? `${job.id}:${setup.now}` : null;
}

/** The three rows of the progress card, in the order the parts run. */
export function rowsOf(
  i18n: I18n,
  input: {
    readonly job: JobSnapshot;
    readonly setup: SetupProgress;
    readonly engine: string;
    readonly transfer?: Transfer | null;
    /** The jobs of the snapshot, to word the cause an engine install ended for; without them the daemon's words stand. */
    readonly jobs?: readonly JobSnapshot[];
  },
): readonly PartRow[] {
  const { job, setup, engine } = input;
  const context: Context = { i18n, engine, setup, job, over: !isOpen(job), transfer: input.transfer ?? null, jobs: input.jobs ?? [] };
  return SETUP_PARTS.map((part) => rowOf(context, part));
}
