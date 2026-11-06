// What the Energy card says, worked out from the daemon's ledger answer (`GET /energy/history`) and
// the part of the PC the person looks at: Total (the default), CPU or GPU. Pure, so a test can run it
// over every state. Every number is a field of the daemon's document: this picks the fields of the
// chosen part and formats them, and adds nothing up. A part nobody measured is `null` and says so;
// a cost needs the daemon's price; the hero is the cost when there is a price and the energy when
// there is not.
import type { EnergyHistory, EnergySources } from '../../api/energy';
import type { I18n, MessageKey } from '../../i18n';
import { MIDDLE_DOT, SPACE } from '../../lib/symbols';
import { energyText, money } from '../energy/format';
import type { TariffInForce } from '../energy/tariff';
import type { RangeId } from './series';

export type Part = 'total' | 'cpu' | 'gpu';

export const PARTS: readonly Part[] = ['total', 'cpu', 'gpu'];

const PART_WORD: Readonly<Record<Part, MessageKey>> = {
  total: 'activity.energy.part.total',
  cpu: 'activity.energy.part.cpu',
  gpu: 'activity.energy.part.gpu',
};

const OVER: Readonly<Record<RangeId, MessageKey>> = {
  m5: 'activity.energy.over.m5',
  h1: 'activity.energy.over.h1',
  d1: 'activity.energy.over.d1',
};

const PART_OVER: Readonly<Record<RangeId, MessageKey>> = {
  m5: 'activity.energy.partOver.m5',
  h1: 'activity.energy.partOver.h1',
  d1: 'activity.energy.partOver.d1',
};

const PART_LONG: Readonly<Record<Part, MessageKey>> = {
  total: 'activity.energy.partLong.total',
  cpu: 'activity.energy.partLong.cpu',
  gpu: 'activity.energy.partLong.gpu',
};

const LEGEND: Readonly<Record<Part, MessageKey>> = {
  total: 'activity.energy.legend.total',
  cpu: 'activity.energy.legend.cpu',
  gpu: 'activity.energy.legend.gpu',
};

/** `in the last 1 h`: the range in the words of the card. */
export function overWords(i18n: I18n, range: RangeId): string {
  return i18n.dynamic(OVER[range]);
}

/** The words of a part: Total, CPU or GPU. */
export function partWord(i18n: I18n, part: Part): string {
  return i18n.dynamic(PART_WORD[part]);
}

/** Which parts this PC reports; a part without a sensor cannot be chosen. */
export interface PartsAvailable {
  readonly cpu: boolean;
  readonly gpu: boolean;
}

/** The parts a set of sources reports; before any answer both are offered. */
export function partsAvailable(sources: EnergySources | null): PartsAvailable {
  return sources === null ? { cpu: true, gpu: true } : { cpu: sources.cpu !== null, gpu: sources.gpu !== null };
}

/**
 * The part the figures of `part` are, given what this PC reports: the total of a PC with no CPU
 * sensor is the GPU alone, and the legend and the summary say so instead of "CPU and GPU together".
 */
export function reportedPart(part: Part, sources: EnergySources): Part {
  if (part !== 'total') return part;
  if (sources.cpu === null && sources.gpu !== null) return 'gpu';
  if (sources.gpu === null && sources.cpu !== null) return 'cpu';
  return part;
}

/** The part to show: the one chosen, or Total while the chosen one is not reported on this PC. */
export function effectivePart(chosen: Part, available: PartsAvailable): Part {
  if (chosen === 'cpu' && !available.cpu) return 'total';
  if (chosen === 'gpu' && !available.gpu) return 'total';
  return chosen;
}

export interface EnergyCardView {
  /** The big figure: the cost at the daemon's price, else the energy; `null` while nothing was measured. */
  readonly hero: { readonly kind: 'cost' | 'kwh'; readonly text: string } | null;
  /** The hero is a cost, so it carries the Estimate label. */
  readonly estimate: boolean;
  /** `in the last 1 h` or `CPU, in the last 1 h`; the words of the range are the card's own, one per range. */
  readonly over: string;
  /** The energy of the part when the hero is the cost (the hero is the energy otherwise). */
  readonly kwh: string | null;
  /** The rest of the line under the hero: the split by part, "GPU only", how much was measured. */
  readonly detail: string | null;
  readonly meanW: number | null;
  readonly peakW: number | null;
  /** Watts of the part per bucket, oldest first; `null` is a bucket nothing was measured in. */
  readonly values: readonly (number | null)[];
  /** The start of each bucket. */
  readonly times: readonly number[];
  readonly summary: string;
  readonly legend: MessageKey;
  /** Sentences under the figures: a part this PC does not report, no sensor at all, no price. */
  readonly notes: readonly MessageKey[];
  /** The GPU's energy is worked out from power readings. */
  readonly gpuPower: boolean;
  /** Some bucket between the first and the last measured one has nothing in it. */
  readonly gaps: boolean;
  /** Nothing at all was measured in the range. */
  readonly empty: boolean;
}

type Figures = EnergyHistory['totals'];

function pick<T>(part: Part, values: { readonly total: T; readonly cpu: T; readonly gpu: T }): T {
  return values[part];
}

function wattsOf(figures: Figures | EnergyHistory['buckets'][number], part: Part): number | null {
  return pick(part, { total: figures.total_mean_w, cpu: figures.cpu_mean_w, gpu: figures.gpu_mean_w });
}

/** Whether a null sits between two measured buckets: those are the gaps the legend names. */
export function hasGaps(values: readonly (number | null)[]): boolean {
  const measured = values.flatMap((value, index) => (value === null ? [] : [index]));
  const first = measured[0];
  const last = measured.at(-1);
  if (first === undefined || last === undefined) return false;
  return values.slice(first, last + 1).some((value) => value === null);
}

/** The sentence for a PC that does not report a part, when the total is the other part alone (or nothing). */
export function sourceNote(sources: EnergySources, part: Part): MessageKey | null {
  const { cpu, gpu } = sources;
  if (cpu === null && gpu === null) return 'activity.energy.noSource';
  if (part === 'total' && cpu === null) return 'activity.energy.noCpu';
  if (part === 'total' && gpu === null) return 'activity.energy.noGpu';
  return null;
}

/** Whether this PC reports `part`: the total is reported when either part is. */
export function reports(sources: EnergySources, part: Part): boolean {
  return part === 'cpu' ? sources.cpu !== null : part === 'gpu' ? sources.gpu !== null : sources.cpu !== null || sources.gpu !== null;
}

function notesOf(history: EnergyHistory, part: Part, priced: boolean): readonly MessageKey[] {
  const note = sourceNote(history.sources, part);
  return [...(note === null ? [] : [note]), ...(priced ? [] : (['activity.energy.noPrice'] as const))];
}

/** The line under the hero, after the energy: the split, which part is alone, how much of the range was measured. */
function detailOf(history: EnergyHistory, part: Part, seconds: number, i18n: I18n): readonly string[] {
  const { t, format } = i18n;
  const { totals } = history;
  const pieces: string[] = [];
  if (part === 'total') {
    if (totals.cpu_wh !== null && totals.gpu_wh !== null) {
      pieces.push(t('activity.energy.split', { cpu: energyText(totals.cpu_wh, i18n), gpu: energyText(totals.gpu_wh, i18n) }));
    } else if (totals.cpu_wh !== null) {
      pieces.push(t('activity.energy.cpuOnly'));
    } else if (totals.gpu_wh !== null) {
      pieces.push(t('activity.energy.gpuOnly'));
    }
  }
  if (totals.span_s > 0 && seconds > 0 && seconds < 0.99 * totals.span_s) {
    pieces.push(t('activity.energy.covered', { measured: format.duration(seconds * 1000), span: format.duration(totals.span_s * 1000) }));
  }
  return pieces;
}

/** The card for `part` over the answer `history` of `range`. */
export function energyCardView(history: EnergyHistory, part: Part, tariff: TariffInForce | null, range: RangeId, i18n: I18n): EnergyCardView {
  const { t, format } = i18n;
  const { totals } = history;
  const wh = pick(part, { total: totals.total_wh, cpu: totals.cpu_wh, gpu: totals.gpu_wh });
  const cost = pick(part, { total: totals.total_cost, cpu: totals.cpu_cost, gpu: totals.gpu_cost });
  const seconds = pick(part, { total: totals.recorded_s, cpu: totals.cpu_s, gpu: totals.gpu_s });
  const priced = tariff !== null && history.currency !== null;
  const hero =
    priced && cost !== null && history.currency !== null
      ? ({ kind: 'cost', text: money(cost, history.currency, i18n) } as const)
      : wh === null
        ? null
        : ({ kind: 'kwh', text: energyText(wh, i18n) } as const);
  const values = history.buckets.map((bucket) => wattsOf(bucket, part));
  const meanW = wattsOf(totals, part);
  const peakW = pick(part, { total: totals.total_peak_w, cpu: totals.cpu_peak_w, gpu: totals.gpu_peak_w });
  const partText = partWord(i18n, part);
  const shown = reportedPart(part, history.sources);
  const over = i18n.dynamic(OVER[range]);
  const watts = (value: number): string => format.number(value, 0);
  const detail = detailOf(history, part, seconds, i18n);
  return {
    hero,
    estimate: hero?.kind === 'cost',
    over: part === 'total' ? over : i18n.dynamic(PART_OVER[range], { part: partText }),
    kwh: hero?.kind === 'cost' && wh !== null ? energyText(wh, i18n) : null,
    detail: detail.length === 0 ? null : detail.join(`${SPACE}${MIDDLE_DOT}${SPACE}`),
    meanW,
    peakW,
    values,
    times: history.buckets.map((bucket) => bucket.start_ms),
    summary:
      meanW === null
        ? t('activity.energy.summaryIdle', { part: i18n.dynamic(PART_LONG[shown]), over })
        : t('activity.energy.summary', { part: i18n.dynamic(PART_LONG[shown]), over, mean: watts(meanW), peak: watts(peakW ?? meanW) }),
    legend: LEGEND[shown],
    notes: notesOf(history, part, priced),
    gpuPower: history.sources.gpu === 'power' && part !== 'cpu',
    gaps: hasGaps(values),
    empty: hero === null && values.every((value) => value === null),
  };
}
