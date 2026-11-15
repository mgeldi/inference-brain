// The page head of the start page, worked out from the live state: the title, the state glyph and
// label, the (at most three) facts, and which actions the state offers. Pure; the words come from
// the catalog through the `I18n` it is given, so a test can run it in both languages.
import type { Dashboard, ProductSnapshot } from '../../api';
import type { GlyphName } from '../../components/state/glyphs';
import { borrowerHoldsGpu, lastRequestedLine, lentTitle, modelOnGpu, type LiveKind, type LiveState } from '../../app/liveState';
import type { I18n } from '../../i18n';
import { MIDDLE_DOT } from '../../lib/symbols';
import { faultOfKey, faultSentence, faultWaysForKey, type CardFault } from '../models/fault';
import { fallbackOf, type FallbackOffer } from './fallback';
import { engineOf, rowOf } from './homeData';
import { gbFromMib } from '../../lib/size';

/** The buttons a head can hold; `Home` binds each to what it does. */
export type HeadAction =
  | 'switch'
  | 'wake'
  | 'start'
  | 'retry'
  | 'cancel'
  | 'takeBack'
  | 'startAgain'
  | 'setUp'
  | 'chooseModel'
  | 'logs';

/** The entries of the "more actions" menu. The strip of the running model adds the switch, whose
 *  list opens on the model's name; the head's own states never offer it there. */
export type MoreEntry = 'stop' | 'restart' | 'fallback' | 'logs' | 'switch';

export interface HeadModel {
  readonly title: string;
  readonly glyph: GlyphName;
  readonly label: string;
  readonly facts: readonly string[];
  /**
   * A line of secondary information under the state line, or `null`. While the GPU is lent and none
   * of the daemon's models is loaded it names the model last asked for and says it is not loaded;
   * that model is never the title.
   */
  readonly secondary: string | null;
  /** The first is the primary button when `primary` is set. */
  readonly actions: readonly HeadAction[];
  readonly primary: HeadAction | null;
  readonly more: readonly MoreEntry[];
  /** The switch to the fallback model, when `more` holds it: which model, and whether it already runs. */
  readonly fallback: FallbackOffer | null;
  /**
   * The model a start would load cannot start as it is set up (a default kept by an update): in
   * every state the head says why in `secondary` and draws the fault's ways out (`FaultActions`),
   * under the page head or the strip; where it would offer a start, a retry or a wake, it offers
   * none.
   */
  readonly fault: { readonly key: string; readonly name: string; readonly fault: CardFault } | null;
}

/** What the head reads besides the live state. */
export interface HeadInput {
  readonly live: LiveState;
  readonly dashboard: Dashboard | null;
  readonly product: ProductSnapshot | null;
  readonly daemonStopped: boolean;
  readonly nowMs: number;
}

const MAX_FACTS = 3;

/** The model a start or a wake would load: the one the state is about, else the catalog's default. */
export function startTarget(live: LiveState, dashboard: Dashboard | null): string | null {
  if (live.model !== null) return live.model.key;
  const fallback = dashboard?.models.default_model ?? '';
  return fallback === '' ? null : fallback;
}

function factsOf(input: HeadInput, i18n: I18n): string[] {
  const { live, dashboard, product, nowMs } = input;
  const { t, dynamic, format } = i18n;
  if (dashboard === null) return [];
  const status = dashboard.status;
  const row = rowOf(dashboard, live.model?.key ?? null);
  const engine = engineOf(row, i18n);
  const saved = (status.hibernation.cache_usage?.bytes ?? 0) > 0;
  const facts: (string | null)[] = [];
  switch (live.kind) {
    case 'ready': {
      const ready = readyForMs(dashboard);
      facts.push(modelOnGpu(dashboard) ? t('home.fact.onGpu') : null, engine);
      facts.push(ready === null ? null : t('home.fact.upFor', { time: format.duration(ready) }));
      break;
    }
    case 'loading': {
      const elapsed = status.startup?.elapsed_ms ?? 0;
      facts.push(...live.details.map((detail) => dynamic(detail.key, detail.values)), engine);
      facts.push(elapsed > 0 ? t('home.fact.loadingFor', { time: format.duration(elapsed) }) : null);
      break;
    }
    case 'restoring':
      facts.push(engine);
      break;
    case 'sleeping':
      facts.push(t(status.hibernation.conversation_kept ? 'home.fact.memorySaved' : 'live.reloadsCold'));
      break;
    case 'lent': {
      const holder = status.lease.holders[0];
      // The title already says to whom the card is lent when none of the daemon's models is on it.
      facts.push(holder === undefined || borrowerHoldsGpu(live) ? null : t('home.fact.lentTo', { holder: holder.holder }));
      facts.push(holder === undefined ? null : t('home.fact.lentFor', { time: format.duration(nowMs - holder.since_ms) }));
      facts.push(saved ? t('home.fact.memorySaved') : null);
      break;
    }
    case 'failed':
    case 'stopped':
      facts.push(...live.details.map((detail) => dynamic(detail.key, detail.values)));
      break;
    case 'none': {
      const gpu = dashboard.gpu;
      const card = gpu?.available === true && (gpu.memory_total_mib ?? 0) > 0 ? gpu : null;
      const runtime = product?.runtimes[0]?.label ?? null;
      facts.push(card === null ? null : t('home.fact.detected', { gpu: card.name, size: gbFromMib(i18n, card.memory_total_mib ?? 0) }));
      facts.push(runtime === null ? null : t('home.fact.installed', { engine: runtime }));
      break;
    }
    default:
      break;
  }
  return facts.filter((fact): fact is string => fact !== null && fact !== '').slice(0, MAX_FACTS);
}

type Actions = Pick<HeadModel, 'actions' | 'primary' | 'more'>;

function actionsOf(live: LiveState, hasTarget: boolean, daemonHeard: boolean): Actions {
  switch (live.kind) {
    // nothing is set up and no daemon answers: the way on is the setup, not a start of the service
    case 'none':
      return daemonHeard ? { actions: [], primary: null, more: [] } : { actions: ['setUp'], primary: 'setUp', more: [] };
    case 'ready':
      return { actions: ['switch'], primary: null, more: ['stop', 'restart', 'logs'] };
    case 'loading':
      return { actions: ['cancel'], primary: null, more: ['logs'] };
    case 'restoring':
      return { actions: [], primary: null, more: ['logs'] };
    case 'sleeping':
      return { actions: ['wake', 'switch'], primary: 'wake', more: ['logs'] };
    case 'lent':
      return { actions: ['takeBack'], primary: null, more: ['logs'] };
    case 'failed':
      return { actions: hasTarget ? ['retry', 'logs'] : ['chooseModel', 'logs'], primary: hasTarget ? 'retry' : null, more: [] };
    case 'stopped':
      return { actions: hasTarget ? ['start', 'switch'] : ['chooseModel'], primary: hasTarget ? 'start' : null, more: ['logs'] };
    case 'gone':
      return { actions: ['startAgain'], primary: 'startAgain', more: [] };
    default:
      return { actions: [], primary: null, more: [] };
  }
}

/**
 * The fault of the model a start would load, in whatever state the app is: a model the owner
 * stopped, one that failed, one parked asleep, one that stands in the record of a daemon that is
 * gone. A start of it would only be refused, and the person reads why and the ways out whatever
 * brought the state about (N3: an explicit stop carried over from the previous session).
 */
function startFaultOf(input: HeadInput): HeadModel['fault'] {
  const { live, dashboard, product } = input;
  const key = startTarget(live, dashboard);
  const fault = key === null ? null : faultOfKey(product, key);
  if (key === null || fault === null) return null;
  const row = dashboard === null ? undefined : rowOf(dashboard, key);
  return { key, name: row === undefined || row.display_name === '' ? key : row.display_name, fault };
}

/** The actions while the model a start would load cannot start: choose another, or read the logs. */
const FAULTED: Actions = { actions: ['switch'], primary: null, more: ['logs'] };

/** The states whose actions start the model the state is about: a start, a retry, a wake. */
const STARTS: ReadonlySet<LiveKind> = new Set<LiveKind>(['stopped', 'failed', 'sleeping']);

/** `actions` with the fallback entry in the menu: after Restart, before the logs. */
function withFallback(actions: Actions, offer: FallbackOffer | null): Actions {
  if (offer === null) return actions;
  const before = actions.more.filter((entry) => entry !== 'logs');
  const after = actions.more.filter((entry) => entry === 'logs');
  return { ...actions, more: [...before, 'fallback', ...after] };
}

/** The head of the start page for one live state. */
export function headOf(input: HeadInput, i18n: I18n): HeadModel {
  const { live, dashboard, daemonStopped } = input;
  const { t, dynamic } = i18n;
  const lentToBorrower = borrowerHoldsGpu(live);
  const title = lentToBorrower
    ? lentTitle(live, i18n)
    : live.kind === 'gone' || live.kind === 'connecting'
      ? t('live.service')
      : live.model === null
        ? t('home.head.noModel')
        : live.model.name;
  const label = live.kind === 'gone' && daemonStopped ? t('home.gone.stoppedLabel') : dynamic(live.label);
  const hasTarget = startTarget(live, dashboard) !== null;
  const fallback = fallbackOf(live, dashboard);
  const fault = startFaultOf(input);
  const starts = fault !== null && STARTS.has(live.kind);
  const actions = withFallback(starts ? FAULTED : actionsOf(live, hasTarget, dashboard !== null), fallback);
  const engine = fault === null || dashboard === null ? null : engineOf(rowOf(dashboard, fault.key), i18n);
  // The sentence names the ways the head draws, and no other (Home removes no card).
  const secondary =
    fault !== null
      ? faultSentence(fault.fault, engine ?? '', i18n, faultWaysForKey(fault.fault, input.product, fault.key, false))
      : lentToBorrower
        ? lastRequestedLine(live, i18n)
        : null;
  return { title, glyph: live.glyph, label, facts: factsOf(input, i18n), secondary, ...actions, fallback, fault };
}

/** The head as one line for tests and announcements: `Ready · on the GPU · llama.cpp`. */
export function headLine(head: HeadModel): string {
  return [head.label, ...head.facts].join(` ${MIDDLE_DOT} `);
}

/**
 * How long the model has been ready, in milliseconds: the uptime runs from the start of the launch,
 * and the startup says how long the loading took. `null` when the daemon states no uptime. The head
 * and the strip's badge both say this one figure.
 */
export function readyForMs(dashboard: Dashboard): number | null {
  const uptime = dashboard.telemetry?.uptime_ms ?? null;
  return uptime === null ? null : Math.max(0, uptime - (dashboard.status.startup?.ready_ms ?? 0));
}
