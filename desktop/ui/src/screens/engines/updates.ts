// How many engines have something newer to take, for the sidebar: the same reckoning as the Engines
// page (`overviewOf`), over the facts of the last look, and a look of its own once a day while the
// person has the offers on. Loaded apart from the window's first script.
import type { IbApi } from '../../api';
import type { ProductSnapshot } from '../../api/types';
import { overview as overviewOf } from './model';

/** How old the last look at the release feeds may be before the window asks for another. */
export const LOOK_AFTER_MS = 24 * 60 * 60_000;

/**
 * The engines with an update. The release feeds are asked only while the offers are on and the last
 * look is a day old; the product then folds and limits the checks as it does for the Engines page.
 */
export async function countUpdates(engines: NonNullable<IbApi['engines']>, product: ProductSnapshot, nowMs: number): Promise<number> {
  let facts = await engines.facts();
  const overview = overviewOf({ product, dashboard: null, facts });
  if (overview.offersEnabled && nowMs - (facts.feed.checked_ms ?? 0) >= LOOK_AFTER_MS) facts = await engines.checkNow();
  return overviewOf({ product, dashboard: null, facts }).updates;
}
