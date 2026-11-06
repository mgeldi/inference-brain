// The typed profile's refusal, in the window's language (PL1). The preview's gate carries a refusal
// twice: the stable `code` of its kind with the names its words fill (`field`, `option`), and the
// library's own sentence. The window maps the code — the words are `lift.*` of the catalogs, in
// English and in German — so a German page answers in German. `liftWords` is the window's own
// sentence, `null` for a gate that carries no code this build words (an older shell's gate, a
// refusal of a kind with no words of its own); `liftSentence` falls back to the library's sentence
// behind a lead that marks it as its words, for a place that has no lead of its own. Nothing here
// reads a sentence: a refusal is only ever a code.
import type { I18n, MessageKey } from '../../i18n';

/** The refusal kinds the window words, by the code the gate carries (`lift::LiftError::refusal`). */
export const LIFT_KEYS = {
  order_not_representable: 'lift.order_not_representable',
  carrier_in_tail: 'lift.carrier_in_tail',
  no_typed_form: 'lift.no_typed_form',
  slot_count_unstated: 'lift.slot_count_unstated',
  slot_count_unreadable: 'lift.slot_count_unreadable',
  raw_outranks_key: 'lift.raw_outranks_key',
  ambiguous_abbreviation: 'lift.ambiguous_abbreviation',
} as const satisfies Record<string, MessageKey>;

/** The kinds the window has words for. */
export type LiftCode = keyof typeof LIFT_KEYS;

/** A locked gate of the preview: its code, the names its words fill, and the library's own sentence. */
export interface RefusalLike {
  readonly reason: string;
  readonly code?: string;
  readonly field?: string | null;
  readonly option?: string | null;
}

/** Whether this build words the code of a refusal (a gate of an older shell carries none). */
export function isLiftCode(code: string): code is LiftCode {
  return Object.hasOwn(LIFT_KEYS, code);
}

/** The refusal's own words, or `null` when this build has none for its code: a caller that stands
 * behind a lead of its own shows the library's sentence as it is. */
export function liftWords(i18n: I18n, refusal: RefusalLike): string | null {
  if (refusal.code === undefined || !isLiftCode(refusal.code)) return null;
  return i18n.dynamic(LIFT_KEYS[refusal.code], { field: refusal.field ?? '', option: refusal.option ?? '' });
}

/** The refusal where the window has no lead of its own: its words, or the library's sentence marked
 * as the engine's own (`lift.lead`). */
export function liftSentence(i18n: I18n, refusal: RefusalLike): string {
  return liftWords(i18n, refusal) ?? i18n.t('lift.lead', { sentence: refusal.reason });
}
