// The words of the extended memory: what the page says of a memory past the length the model was
// trained for, who vouches for it, what is set beside it, and where the slider simply ends. Every
// sentence is the catalog's; this file picks which and fills it. Pure, so that a test reads each
// basis in both languages without drawing the page.
import type { I18n } from '../../i18n';
import type { ContextReach, KnobEdit } from '../../api/preview';
import { KNOB } from './knobs';
import { inZone, rowWordOf, stopFor, type Extension } from './reach';
import { kText } from './words';

/** What the Memory control says beyond its helper. */
export interface ReachWords {
  /** Added to the helper line of a stop past the trained length; `null` for a stop within it. */
  readonly sentence: string | null;
  /** The paragraphs of the information bubble that belong to the extension (what it does, and where it is described). */
  readonly info: readonly string[];
  /** The cache window that is set beside an extended memory, as the page says it; `null` when none is staged. */
  readonly window: string | null;
  /** The one sentence at the end of a slider that has nothing beyond the model's own length; `null` elsewhere. */
  readonly limit: string | null;
}

/** What the words are worked out from. */
export interface ReachInput {
  readonly reach: ContextReach | null;
  readonly extension: Extension | null;
  /** The memory shown, in tokens per slot. */
  readonly tokens: number;
  /** The last stop of the slider. */
  readonly last: number;
  /** The typed edits staged. */
  readonly edits: readonly KnobEdit[];
  /** The fields the Expert view staged itself (a companion it set is the Expert view's own). */
  readonly expert: Readonly<Record<string, string>>;
}

/** The factor of a stop as the sentence says it: the source's own, or worked out here where the source states none. */
function factorOf(i18n: I18n, extension: Extension, scale: string): string {
  return i18n.t(extension.scaleStated ? 'modelDetail.context.extended.factor' : 'modelDetail.context.extended.factorDerived', { factor: scale });
}

/**
 * The sentence of a stop past the trained length: by who vouches for the extension, or "by hand" for
 * a row that has its own rope words. "Trained for" is the length the makers trained the model for
 * (the extension's original), which a model whose file states a longer header (Qwen3: 40K for 32K)
 * does not share with `trained_tokens`.
 */
function sentenceOf(i18n: I18n, { reach, extension, tokens }: ReachInput): string | null {
  if (reach === null || !inZone(reach, tokens)) return null;
  if (extension === null) return rowWordOf(reach) === 'custom' ? i18n.t('modelDetail.context.extended.custom') : null;
  const scale = stopFor(extension, tokens)?.scale ?? '';
  const values = { trained: kText(i18n, extension.original), factor: factorOf(i18n, extension, scale), max: kText(i18n, extension.max) };
  return i18n.t(`modelDetail.context.extended.${extension.basis}`, values);
}

/** The window the offer writes beside an extended size, when it is among the staged edits. */
function windowOf(i18n: I18n, { reach, tokens, edits, expert }: ReachInput): string | null {
  if (reach === null || !inZone(reach, tokens) || KNOB.residentWindow in expert) return null;
  const window = edits.find((edit) => edit.field === KNOB.residentWindow);
  const size = window === undefined ? Number.NaN : Number(window.value);
  return Number.isSafeInteger(size) && size > 0 ? i18n.t('modelDetail.context.extended.window', { size: kText(i18n, size) }) : null;
}

/**
 * Where the model's own length is the end: the library knows the file's length and offers no
 * extension, and the row's rope words are not the person's own. The sentence says whose limit it is:
 * the model's (no entry for it, or nothing longer described) or this engine's (the table documents a
 * longer reach for the model, which this engine does not offer). At any other stop, and where the
 * library offers one, the page says nothing.
 */
function limitOf(i18n: I18n, { reach, tokens, last }: ReachInput): string | null {
  if (reach === null || tokens !== last) return null;
  if (reach.extension !== null || rowWordOf(reach) === 'custom') return null;
  return i18n.t(reach.family?.extends === true ? 'modelDetail.context.limitEngine' : 'modelDetail.context.limit');
}

export function reachWords(i18n: I18n, input: ReachInput): ReachWords {
  const { extension } = input;
  const info =
    extension === null ? [] : [i18n.t('modelDetail.context.extended.info'), i18n.t('modelDetail.context.extended.source', { source: extension.source })];
  return { sentence: sentenceOf(i18n, input), info, window: windowOf(i18n, input), limit: limitOf(i18n, input) };
}
