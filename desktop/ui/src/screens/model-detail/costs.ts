// The per-option prices of the model page, worked out from what the shell answers and nothing else:
// the line a preset card states, the tone of a cost chip, the largest memory stop the card still
// holds, and the words of an option that has no price. Pure: a test reads every one of them over the
// documents of the scenarios, and no screen adds arithmetic of its own.
//
// The numbers come from `api/costs.ts` — the library's estimate of each candidate launch — and the
// memory figures are MiB throughout, as the answer states them. `api/preview.ts`'s `gibOf` is the
// only conversion, the same one the rail uses.
import type { I18n } from '../../i18n';
import { MIDDLE_DOT } from '../../lib/symbols';
import type { CostGapState, CostOption } from '../../api/costs';
import { presetOffer, type PresetId } from './choices';
import type { ProfilePreview } from '../../api/preview';
import { KNOB, valueOf } from './knobs';
import { MIB_PER_GIB, gbFromMib, placementFromMib } from '../../lib/size';

/** The ids the page asks its prices by, in one place: the shell answers each candidate by its id. */
export const COST_ID = {
  preset: (id: PresetId): string => `preset:${id}`,
  kv: (type: string): string => `kv:${type}`,
  placement: (choice: string): string => `place:${choice}`,
  layers: (count: number): string => `place:layers:${String(count)}`,
  speculative: (mode: string): string => `spec:${mode}`,
  depth: (count: number): string => `spec:depth:${String(count)}`,
  context: (tokens: number): string => `ctx:${String(tokens)}`,
} as const;

/** The cache types as the card says them: the words of the two the presets use, the file's own for the rest. */
const CACHE_WORDS: Readonly<Record<string, string>> = {
  f16: '16',
  bf16: '16',
  f32: '32',
  q8_0: '8',
  q4_0: '4',
};

/** The bits a cache type is kept at, as the card words it: 16 for `f16`, 8 for `q8_0`, and the
 * engine's own word for a type the page has no name for. The words belong here, not to a card. */
export function cacheBits(type: string): string {
  return CACHE_WORDS[type] ?? type;
}

/** One of the two things a preset really sets. */
export type PresetSetting =
  /** The precision the memory cache is kept at, in bits, as the engine names its type. */
  | { readonly kind: 'cache'; readonly bits: string; readonly type: string }
  /** How far ahead the launch looks: the draft tokens per step. */
  | { readonly kind: 'ahead'; readonly depth: number }
  /** The file carries no look-ahead head, so the preset asks for none. */
  | { readonly kind: 'no-ahead' };

/**
 * What `id` sets, read off the bundle the preset **is** (`choices.ts` builds it from the model
 * file's MTP head, and the engine's gates say whether the launch can take it): the memory-cache
 * precision and the look-ahead, and nothing else. Gedächtnis, Nachdenken and Platzierung are not in
 * a preset, so no card names them — the page says what they are in one shared line.
 */
export function presetSettings(
  preview: ProfilePreview | null,
  id: PresetId,
  mtpHead: boolean | null,
): readonly PresetSetting[] {
  const offer = presetOffer(preview, id, mtpHead);
  if (!offer.ok) return [];
  const stated = new Map(offer.edits.map((edit) => [edit.field, edit.value]));
  const type = stated.get(KNOB.kvK) ?? stated.get(KNOB.kvV) ?? null;
  const settings: PresetSetting[] = [];
  if (type !== null && type !== '') {
    settings.push({ kind: 'cache', bits: cacheBits(type), type });
  }
  const mode = stated.get(KNOB.speculativeMode);
  if (mode === 'off') {
    settings.push({ kind: 'no-ahead' });
  } else if (mode === 'mtp') {
    const depth = Number(stated.get(KNOB.speculativeDepth) ?? '');
    settings.push(Number.isInteger(depth) && depth > 0 ? { kind: 'ahead', depth } : { kind: 'no-ahead' });
  }
  return settings;
}

/** The tone of a price: the side memory card's thresholds, read off the verdict of that option. */
export type ChipTone = 'neutral' | 'tight' | 'nofit' | 'unknown';

/** The same thresholds, from a verdict already read: the rail's own words beside the page. */
export function toneOfVerdict(kind: 'fits' | 'tight' | 'nofit' | 'unknown', spills = false): ChipTone {
  if (kind === 'nofit') return 'nofit';
  if (kind === 'tight') return 'tight';
  if (kind === 'fits') return 'neutral';
  return spills ? 'neutral' : 'unknown';
}

export function chipTone(option: CostOption | null | undefined): ChipTone {
  if (option === null || option === undefined) return 'unknown';
  switch (option.verdict.state) {
    case 'nofit':
      return 'nofit';
    case 'tight':
      return 'tight';
    case 'fits':
      return 'neutral';
    case 'unknown':
      // A launch that leaves weights in system memory has no whole figure to judge, and the page
      // says where they stand instead of giving it a tone.
      return option.spills ? 'neutral' : 'unknown';
  }
}

/** The MiB of a price, and the stable word for why there is none: `null` figures price nothing. */
export interface Price {
  readonly mib: number | null;
  /** The gap's word, when the option has no price: the page shows "–" and names this reason. */
  readonly gap: CostGapState | null;
}

export function priceOf(option: CostOption | null | undefined, part: 'gpu' | 'weightsGpu' | 'weightsRam' | 'cache' | 'draft'): Price {
  if (option === null || option === undefined) return { mib: null, gap: null };
  const mib = part === 'gpu'
    ? option.gpu_mib
    : part === 'weightsGpu'
      ? option.weights_gpu_mib
      : part === 'weightsRam'
        ? option.weights_ram_mib
        : part === 'draft'
          ? option.draft_mib
          : option.estimate.kv_mib;
  return { mib, gap: mib === null ? (option.gap?.state ?? 'weights_unpriced') : null };
}

/** The card's whole size, as the answer states it: the figure a verdict of `nofit` is measured over. */
export function cardMib(preview: { readonly gpu: { total_mib: number | null } } | null): number | null {
  return preview?.gpu.total_mib ?? null;
}

/**
 * The largest of `stops` whose launch the card still holds, from **one** estimate: the cache grows
 * linearly with the context, and every other part of the estimate stays as it is. `tokens` is the
 * context that estimate was made at; `card` is the whole card, which is what "does not fit" is
 * measured over (a restart of the row gives back what its launch holds).
 *
 * `null` is a price that cannot be carried to a stop (no cache figure, no card), and never a stop
 * the page did not ask about; the smallest stop is the answer when even it does not fit only when
 * the launch fits it, which is why a `null` says "the page names no stop that fits".
 *
 * An engine whose weights are not on the card (Strata, whose Pack rule keeps the experts in system
 * memory and only a window of the cache on the card) has no total in the estimate
 * (`EstimateInput::parts`), so no stop of it is projected here: the daemon's own fit judges it
 * (`rail.ts`). That is why an extended Strata memory of 512K or 1M is not marked as over the card.
 */
/** The estimate of one launch, as far as a stop's projection reads it: a priced option, a preview,
 * or nothing. */
export type Priced = { readonly estimate: { readonly kv_mib: number | null; readonly total_mib: number | null } } | null | undefined;

export function fitsUpTo(
  price: Priced,
  tokens: number,
  stops: readonly number[],
  card: number | null,
): number | null {
  const cache = price?.estimate.kv_mib ?? null;
  const total = price?.estimate.total_mib ?? null;
  if (cache === null || total === null || card === null || tokens <= 0) return null;
  const fixed = total - cache;
  const perToken = cache / tokens;
  const fits = stops.filter((stop) => fixed + perToken * stop <= card);
  return fits.at(-1) ?? null;
}

/** What an option's price is worth as a line of its own, in the card's words and units. */
export interface PriceWords {
  /** The line the option carries ("26.7 · 0.0", "7.2 GB", "+0.4 GB"), or the dash for no price. */
  readonly text: string;
  /** The tone the price calls for, the card's thresholds. */
  readonly tone: ChipTone;
  /** The tooltip: the same reading in one sentence, and the reason for a dash. */
  readonly title: string;
}

const DASH = '\u2013';
/** The price of one option, said as the control that asks for it says it. */
export function priceWords(i18n: I18n, option: CostOption | null | undefined, kind: 'placement' | 'cache' | 'draft'): PriceWords {
  const { t, format } = i18n;
  const tone = chipTone(option);
  if (option === null || option === undefined) {
    return { text: DASH, tone: 'unknown', title: t('modelDetail.price.pending') };
  }
  const part = kind === 'placement' ? option.gpu_mib : kind === 'cache' ? option.estimate.kv_mib : option.draft_mib;
  if (part === null) {
    const gap = priceOf(option, kind === 'placement' ? 'gpu' : kind === 'cache' ? 'cache' : 'draft').gap ?? 'weights_unpriced';
    return { text: DASH, tone, title: t('modelDetail.price.titleNoPrice', { reason: t(`modelDetail.price.gap.${gap}`) }) };
  }
  if (kind === 'placement') {
    const ram = option.weights_ram_mib ?? 0;
    return {
      text: `${format.number(part / MIB_PER_GIB, 1)}${MIDDLE_DOT}${format.number(ram / MIB_PER_GIB, 1)}`,
      tone,
      title: placementFromMib(i18n, part, ram),
    };
  }
  if (kind === 'cache') {
    return { text: gbFromMib(i18n, part), tone, title: t('modelDetail.price.titleCache', { size: gbFromMib(i18n, part) }) };
  }
  return { text: `+${gbFromMib(i18n, part)}`, tone: 'neutral', title: t('modelDetail.price.titleDraft', { size: gbFromMib(i18n, part) }) };
}

/** System memory below this shows as "0.0 GB": a spill of that size is not one the words can name. */
const SHOWN_AS_ZERO_MIB = 1024 / 20;

/**
 * Whether the words of an option say it leaves weights in system memory: the price says it spills
 * and the system memory it names is a figure the page shows as more than 0.0 GB ("partly
 * in RAM ⚠ 0.0 GB"). A spill with no figure at all still says so.
 */
export function spillsInWords(option: CostOption | null | undefined): boolean {
  if (option?.spills !== true) return false;
  const ram = option.weights_ram_mib;
  return ram === null || ram >= SHOWN_AS_ZERO_MIB;
}

/** The value of the knob a placement option states, read off the option's own price. */
export function spillsWeights(option: CostOption | null | undefined): boolean {
  return option?.spills ?? false;
}

/** The look-ahead depth of the launch, as its preview states it, `null` when it states none. */
export function depthOf(preview: ProfilePreview | null): number | null {
  const value = valueOf(preview, KNOB.speculativeDepth);
  return value !== null && /^\d+$/.test(value) ? Number(value) : null;
}
