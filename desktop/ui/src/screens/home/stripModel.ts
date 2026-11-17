// The strip of the running model: one row at the top of the start page that holds what the page head
// used to say (the name, the state, the time it has run) and the three figures that answer the three
// questions about a model that serves: how fast it answers now, how many requests the public port has
// admitted, and how long an answer takes to begin. It is a card, not a head, so it sits in the page
// where a card sits; the actions are the head's own (`headModel.ts`), with Test and Stop beside them
// and the switch moved to the name and the menu. Pure: everything is worked out here from the
// dashboard, the speed samples and the head model, so a test can run every state in both languages.
import { shownQuant } from '../../lib/quant';
import type { Dashboard, TelemetryHistory } from '../../api';
import type { GlyphName } from '../../components/state/glyphs';
import { borrowerHoldsGpu, loadingPercent, type LiveKind, type LiveState } from '../../app/liveState';
import type { I18n } from '../../i18n';
import { NBSP } from '../../i18n';
import { EN_DASH, MIDDLE_DOT } from '../../lib/symbols';
import { contextOf, engineOf, RANGES, rowOf, speedOf, tokensShort } from './homeData';
import { decodeSpeedOf, enoughTokens, requestsInRange, type SpeedRequest } from '../speed/speedMath';
import { measuredOf } from '../models/measured';
import { readyForMs, type HeadAction, type HeadModel, type MoreEntry } from './headModel';

/** How many of the running model's last requests the median of the first token reads. */
export const TTFT_WINDOW = 20;
/** Before a time the engine measured as an estimate of its own ("approximately"). */
export const TTFT_APPROXIMATE = '≈';

/** The first token of the model's recent requests: the median, and how it was measured. */
export interface FirstToken {
  readonly ms: number;
  /** At least one request of the window reports an estimate, not a measurement. */
  readonly approximate: boolean;
  /** How many requests of the window report a time at all. */
  readonly count: number;
}



/** The middle of `values`: one value for an odd count, the middle of the two for an even one. */
function median(values: readonly number[]): number {
  const sorted = [...values].sort((a, b) => a - b);
  // The count is at least one, so both indices lie in the list; for an odd count they are the same.
  const low = sorted[Math.floor((sorted.length - 1) / 2)] ?? 0;
  const high = sorted[Math.ceil((sorted.length - 1) / 2)] ?? 0;
  return (low + high) / 2;
}

/** The two figures of a recent request the median of the first token reads. */
export interface RequestTime {
  readonly ttft_ms: number | null;
  readonly approximate: boolean;
}

/**
 * The median time to the first token over the requests that report one, of the running model's last
 * `TTFT_WINDOW` requests. `null` when none does: the row then shows an en dash and the reason, never
 * a zero and never a guess.
 */
export function ttftOf(recent: readonly RequestTime[]): FirstToken | null {
  const window = recent.slice(Math.max(0, recent.length - TTFT_WINDOW));
  const times = window.flatMap((request) => (request.ttft_ms === null ? [] : [request.ttft_ms]));
  if (times.length === 0) return null;
  return {
    ms: median(times),
    approximate: window.some((request) => request.ttft_ms !== null && request.approximate),
    count: times.length,
  };
}

/** The three figures the row shows, in that order. */
export type FigureId = 'tps' | 'requests' | 'ttft';

export interface StripFigure {
  readonly id: FigureId;
  readonly label: string;
  /** The number, or `null` when nothing was measured. */
  readonly value: string | null;
  /** What the row draws: the number, or an en dash where it has none. */
  readonly display: string;
  /** Under an en dash: why there is no number. */
  readonly note: string | null;
  readonly tooltip: string;
}

/** The head's actions that the row keeps as buttons: the switch is the name, and the menu. */
type PlainAction = Exclude<HeadAction, 'switch' | 'chooseModel'>;

/** The buttons of the row, beside the menu. `test` sends the quick test, `stop` unloads the model. */
export type StripButton = 'test' | 'stop' | PlainAction;

export interface StripModel {
  /** The catalog key of the model the state is about. */
  readonly key: string;
  /** The model the state is about, by its shown name. */
  readonly name: string;
  /** The name opens the list of the models that can start, where a switch is a choice. */
  readonly pickable: boolean;
  /** What the model is: quant, parameter size, context window and engine, as one line. */
  readonly sub: string | null;
  readonly pill: { readonly glyph: GlyphName; readonly label: string };
  readonly figures: readonly StripFigure[];
  /** The thin bar of a model that loads, in percent; `null` where nothing loads. */
  readonly bar: number | null;
  readonly buttons: readonly StripButton[];
  readonly primary: StripButton | null;
  readonly more: readonly MoreEntry[];
  /** The switch to the fallback model, when the menu holds it: which model, and whether it runs. */
  readonly fallback: HeadModel['fallback'];
}

export interface StripInput {
  readonly live: LiveState;
  readonly dashboard: Dashboard;
  /** The page head of the same state: the row takes its actions and its menu. */
  readonly head: HeadModel;
  /** The speed samples, while the model serves. */
  readonly history: TelemetryHistory | null;
  /** The engine's finished requests, newest first: what the decode figure of the row is read from. */
  readonly requests: readonly SpeedRequest[];
  readonly nowMs: number;
  /** The engine reports no request figures at all (the daemon's `gap`). */
  readonly speedNotReported: boolean;
}

/** Where the row is drawn: every state that is about a model. The rest keeps the page head. */
const NO_STRIP: ReadonlySet<LiveKind> = new Set<LiveKind>(['none', 'connecting', 'reconnecting', 'gone']);

/** Why a figure of this state has no number. */
type ReasonKey = 'home.strip.notMeasured' | 'home.strip.asleep' | 'home.strip.paused';

const REASON: Readonly<Partial<Record<LiveKind, ReasonKey>>> = {
  ready: 'home.strip.notMeasured',
  loading: 'home.strip.notMeasured',
  restoring: 'home.strip.notMeasured',
  stopping: 'home.strip.notMeasured',
  stopped: 'home.strip.notMeasured',
  failed: 'home.strip.notMeasured',
  sleeping: 'home.strip.asleep',
  lent: 'home.strip.paused',
};

function figuresOf(input: StripInput, i18n: I18n): StripFigure[] {
  const { live, dashboard, history, requests, nowMs, speedNotReported } = input;
  const { t, format } = i18n;
  const serving = live.kind === 'ready';
  // An engine that reports no request figures at all says so; a model that does not answer now is
  // "not measured", "asleep" or "paused", the words of the state it is in.
  const missing = speedNotReported ? t('home.strip.notReported') : t(REASON[live.kind] ?? 'home.strip.notMeasured');
  // The speed the row shows is the engine's own per-request figure, token-weighted, over the
  // requests of the last five minutes. An engine that reports none for its requests has only the
  // 5-second samples, whose mean counts prefill, tool time and idle in: the row shows it and says
  // in its tooltip that it is a throughput over wall-clock time.
  const inside = serving ? requestsInRange(requests, nowMs - RANGES.m5, nowMs) : [];
  const answered = decodeSpeedOf(inside);
  // Requests whose answers are too short for a speed (`MIN_SPEED_TOKENS`) say the model's measured
  // speed on this PC where there is one, and none where there is not; never the short answers' own.
  const decode = enoughTokens(answered) ? answered : null;
  const short = answered !== null && decode === null;
  const row = rowOf(dashboard, dashboard.status.model);
  const measured = short && row !== undefined ? (measuredOf(row)?.decode ?? null) : null;
  const latest = serving && !short ? speedOf(history, RANGES.m5).latest : null;
  const speed =
    decode !== null
      ? `${decode.approximate ? `${TTFT_APPROXIMATE}${NBSP}` : ''}${format.number(decode.tps, 0)}`
      : measured !== null
        ? format.number(measured, 0)
        : latest === null
          ? null
          : format.number(latest.value, 0);
  const depth = decode === null ? null : t('home.strip.depth', { size: tokensShort(decode.depthTokens, format, t('unit.thousand'), t('unit.million')) });
  const speedTip =
    decode !== null
      ? t('home.strip.tpsTip', { count: format.number(decode.requests), depth: depth ?? '' })
      : measured !== null
        ? t('home.strip.tpsTipMeasured')
        : t('home.strip.tpsTipSamples');
  const gateway = dashboard.status.request_telemetry.gateway;
  const requests1h = format.number(gateway.started_1h);
  const first = serving ? ttftOf(dashboard.telemetry?.recent_requests ?? []) : null;
  const seconds = (token: FirstToken): string => `${token.approximate ? `${TTFT_APPROXIMATE}${NBSP}` : ''}${format.number(token.ms / 1000, 2)}${NBSP}${t('unit.second')}`;
  const figure = (id: FigureId, label: string, value: string | null, note: string | null, tooltip: string): StripFigure => ({
    id,
    label,
    value,
    display: value ?? EN_DASH,
    note,
    tooltip,
  });
  return [
    figure('tps', t('home.strip.tps'), speed, speed === null ? missing : null, speedTip),
    // The port counts its own requests, so this figure has a number in every state.
    figure('requests', t('home.gap.lastHour'), requests1h, null, t('home.strip.requestsTip')),
    figure(
      'ttft',
      t('home.strip.ttft'),
      first === null ? null : seconds(first),
      first === null ? missing : null,
      t('home.strip.ttftTip', { count: TTFT_WINDOW }),
    ),
  ];
}

/** The state's own line: the time it has run, the percent while it loads, who holds the GPU, why it is silent. */
function pillFacts(input: StripInput, i18n: I18n): readonly string[] {
  const { live, dashboard, nowMs } = input;
  const { t, dynamic, format } = i18n;
  if (live.kind === 'ready') {
    const up = readyForMs(dashboard);
    return up === null ? [] : [format.duration(up)];
  }
  if (live.kind === 'loading') {
    const percent = loadingPercent(dashboard.status);
    return percent === null ? [] : [t('live.percent', { percent })];
  }
  if (live.kind === 'lent') {
    const holder = dashboard.status.lease.holders[0];
    return holder === undefined ? [] : [t('home.fact.lentTo', { holder: holder.holder }), format.duration(nowMs - holder.since_ms)];
  }
  return live.details.map((detail) => dynamic(detail.key, detail.values));
}

/** The parameter size the catalog names a model by, out of its shown name: `35B-A3B`, `27B`. `null`
 *  when the name carries none: a catalog row states no total size of its own, so the row says less,
 *  never a guess. */
export function parametersOf(name: string): string | null {
  const found = /\b\d+(?:\.\d+)?B(?:-A\d+(?:\.\d+)?B)?\b/u.exec(name);
  return found?.[0] ?? null;
}

/** What the model is, in one line: `Q4_K_XL · 35B-A3B · 256K context · llama.cpp`. A part the catalog
 *  has nothing for is left out — joined as an empty one it would stand as a dot beside a dot, which
 *  reads like a word that fell off. */
function subOf(input: StripInput, i18n: I18n): string | null {
  const { live, dashboard } = input;
  const { t, format } = i18n;
  const row = rowOf(dashboard, live.model?.key ?? null);
  if (row === undefined) return null;
  const context = contextOf(dashboard, row).totalTokens;
  const parts: readonly (string | null)[] = [
    shownQuant(row) === '' ? null : shownQuant(row),
    parametersOf(row.display_name),
    context === null ? null : t('home.strip.context', { size: tokensShort(context, format, t('unit.thousand'), t('unit.million')) }),
    engineOf(row, i18n),
  ];
  const line = parts.filter((part): part is string => part !== null && part !== '');
  return line.length === 0 ? null : line.join(` ${MIDDLE_DOT} `);
}

/** The row of the running model, or `null` where the page head stays (no model is in play). */
export function stripOf(input: StripInput, i18n: I18n): StripModel | null {
  const { live, head } = input;
  const model = live.model;
  // A lent card whose borrower holds it keeps the page head: the row is the daemon's model, and none is on the card.
  if (NO_STRIP.has(live.kind) || borrowerHoldsGpu(live) || model === null || model.name === '') return null;
  const pickable = head.actions.includes('switch') || head.actions.includes('chooseModel');
  const plain = head.actions.filter((action): action is PlainAction => action !== 'switch' && action !== 'chooseModel');
  const primary = head.primary === 'switch' || head.primary === 'chooseModel' ? null : head.primary;
  const serving = live.kind === 'ready';
  return {
    key: model.key,
    name: model.name,
    pickable,
    sub: subOf(input, i18n),
    pill: {
      glyph: live.glyph,
      label: [i18n.dynamic(live.label), ...pillFacts(input, i18n)].join(` ${MIDDLE_DOT} `),
    },
    figures: figuresOf(input, i18n),
    bar: live.kind === 'loading' ? loadingPercent(input.dashboard.status) : null,
    buttons: [...(serving ? (['test', 'stop'] as const) : []), ...plain],
    primary,
    // The switch leaves the menu only in the states where it is not a choice; the stop of the menu
    // became the button beside it, and every entry the head had stays.
    more: [...(pickable ? (['switch'] as const) : []), ...head.more.filter((entry) => entry !== 'stop')],
    fallback: head.fallback,
  };
}
