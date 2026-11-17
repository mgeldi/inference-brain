// The host's memory of the rail, read where it is drawn. The host's memory in use moves at every poll
// of a live daemon (and the share the running model holds of it with it), so the model page does not
// read it: the page hands its rail `RamBase`, the part that does not move, and the panel that draws
// the figures (the system memory bar, the verdict that says the host is short) subscribes to the
// rest. A poll then draws that panel and not the page (`rail.ts`, `EstimateRail.tsx`).
import { useCallback } from 'react';

import { useSharedState } from '../../app/AppContext';
import type { AppState } from '../../app/store';
import { modelRamMibOf } from '../home/homeData';
import { ramOf, ramShortOf, type RailPlan, type RamBase, type RamFigures, type RamNow, type RamShort } from './rail';

/** What follows the host in `state`: the memory in use, and what the running model holds of system memory. */
export function ramNowOf(state: AppState): RamNow {
  const { dashboard } = state;
  return { hostUsedMib: dashboard?.host?.memory_used_mib ?? null, modelMib: dashboard === null ? 0 : (modelRamMibOf(dashboard) ?? 0) };
}

/** The host's memory as the rail draws it, as it is now: the same object while it says the same. */
export function useRam(base: RamBase): RamFigures {
  const select = useCallback((state: AppState) => ramOf(base, ramNowOf(state)), [base]);
  return useSharedState(select);
}

/**
 * Whether the launch of `plan` leaves the host less system memory than its reserve (`ramShortOf`), as
 * it is now. `null` while it does not, and the reader then renders for no poll: only a verdict that
 * says the host is short moves with the host.
 */
export function useRamShort(base: RamBase | null, plan: RailPlan | null): RamShort | null {
  const select = useCallback((state: AppState) => (base === null ? null : ramShortOf(plan, ramOf(base, ramNowOf(state)))), [base, plan]);
  return useSharedState(select);
}
