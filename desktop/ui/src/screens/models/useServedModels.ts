// The rows a screen builds its model items from (`buildItems`), as the store keeps them: the served
// list and status, the card they were judged against, and the card's total memory as a number. A
// screen that reads this renders when one of those changes, not on every dashboard tick, which moves
// the board's other figures (the GPU's use, its power, the host's memory) whether or not the list did.
import { useMemo } from 'react';

import { useAppState, useDashboard } from '../../app/AppContext';
import type { ServedModels } from './items';

/** The served models, or `null` before the first dashboard. The same object while none of what it holds changes. */
export function useServedModels(): ServedModels | null {
  const served = useDashboard('models', 'status', 'fit_machine');
  const cardMib = useAppState((state) => state.dashboard?.gpu?.memory_total_mib ?? null);
  return useMemo(
    () => (served === null ? null : { ...served, gpu: cardMib === null ? null : { memory_total_mib: cardMib } }),
    [served, cardMib],
  );
}
