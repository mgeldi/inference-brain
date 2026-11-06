// The electricity price, as a screen reads and writes it: the price in force comes from the
// dashboard's `energy` component (the daemon keeps the timeline, so the terminal dashboard shows
// the same costs), and a change is a control action whose job the screen waits for. It replaces the
// window's own preference: `ui.toml` keeps no price any more.
import { useCallback, useMemo } from 'react';

import type { EnergyState } from '../../api/energy';
import type { TariffEdit } from '../../api/types';
import { useAppState } from '../../app/AppContext';
import { useRunAction, type Outcome } from '../settings/useAction';
import { clearTariff, priceSince, setTariff, type TariffInForce } from './tariff';

export interface TariffState {
  /** The daemon has answered a dashboard: only then is "it has no ledger" a fact and not a wait. */
  readonly known: boolean;
  /** The daemon keeps an energy ledger and a price (the dashboard has an `energy` component): an older one does not. */
  readonly supported: boolean;
  /** The ledger's state; `null` on a daemon that has none. */
  readonly energy: EnergyState | null;
  /** The price in force now; `null` while none is set. */
  readonly tariff: TariffInForce | null;
  /** From when it holds, for "Since 3 Nov"; `null` when not known. */
  readonly since: number | null;
  /** No price has ever been set: the first one applies to the whole history. */
  readonly isFirst: boolean;
  readonly save: (edit: TariffEdit) => Promise<Outcome>;
  readonly clear: () => Promise<Outcome>;
}

/** The price and the two ways to change it. */
export function useTariff(): TariffState {
  const energy = useAppState((state) => state.dashboard?.energy ?? null);
  const known = useAppState((state) => state.dashboard !== null);
  const run = useRunAction();
  const save = useCallback((edit: TariffEdit) => run(setTariff(edit)), [run]);
  const clear = useCallback(() => run(clearTariff()), [run]);
  return useMemo(() => {
    const tariff = energy?.tariff ?? null;
    return { known, supported: energy !== null, energy, tariff, since: priceSince(energy), isFirst: tariff === null, save, clear };
  }, [known, energy, save, clear]);
}
