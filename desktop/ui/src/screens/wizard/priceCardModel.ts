// The electricity price the setup asks for, as data: when the card stands on the last step, and what
// a typed amount becomes. The price is the background service's, written by the same control action
// the Settings → Energy dialog sends (`set_tariff`, see `screens/energy/tariff.ts`); the first price
// ever set holds for the whole history, which is what that dialog does too. Pure, so the condition
// and the draft can be read without drawing a step.
import type { TariffEdit } from '../../api/types';
import { parseAmount } from '../energy/price';
import type { TariffInForce } from '../energy/tariff';

/** The currency of a price the window has never seen: the one the energy screens start from. */
export const FIRST_CURRENCY = 'EUR';

export interface PriceCardState {
  /** The daemon keeps an energy ledger and so can hold a price; an older one answers neither. */
  readonly supported: boolean;
  /** The price in force; `null` while none is set. */
  readonly tariff: TariffInForce | null;
  /** The person pressed "Later" in this window. */
  readonly later: boolean;
}

/**
 * The card asks only while **no price is set** and only where a price can be kept: an energy ledger
 * that already has a price needs no asking, and a daemon without a ledger has nothing to save one
 * in. "Later" leaves the step for this window; the next window that finds no price set asks again.
 */
export function showsPriceCard(state: PriceCardState): boolean {
  return state.supported && state.tariff === null && !state.later;
}

/**
 * What the field sends for the text `amount`: the amount read the way the language writes it, the
 * currency the energy screens use, and "for the whole history", which is what a first price does.
 * `null` for a text that is not a price — nothing is sent for that, and the field says so.
 */
export function priceEdit(amount: string, currency: string = FIRST_CURRENCY): TariffEdit | null {
  const parsed = parseAmount(amount);
  return parsed === null ? null : { per_kwh: parsed, currency, applies: 'whole_history' };
}
