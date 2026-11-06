// The electricity price as the window writes it: the two control actions of the daemon's tariff
// (`ControlAction::SetTariff`, `ControlAction::ClearTariff`) and the date a price shows from. Pure.
import type { EnergyState } from '../../api/energy';
import type { ProductAction, TariffEdit } from '../../api/types';

/** The price in force now: an amount, its currency and the moment it began to hold. */
export type TariffInForce = NonNullable<EnergyState['tariff']>;

/** `set_tariff` as the window sends it: a control action, the edit's fields beside the tag. */
export function setTariff(edit: TariffEdit): ProductAction {
  return { action: 'control', command: { action: 'set_tariff', ...edit } };
}

/** `clear_tariff`: every price goes, the energy stays. */
export function clearTariff(): ProductAction {
  return { action: 'control', command: { action: 'clear_tariff' } };
}

/**
 * From when the price shown holds. The first price applies to the whole history, so its step begins
 * at 0: the date is then the start of the history the ledger holds. `null` when neither is known.
 */
export function priceSince(state: EnergyState | null): number | null {
  const tariff = state?.tariff ?? null;
  if (tariff === null) return null;
  if (tariff.since_ms > 0) return tariff.since_ms;
  return state?.recorded_since_ms ?? null;
}
