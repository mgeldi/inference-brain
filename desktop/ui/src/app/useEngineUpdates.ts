// The number at "Engines" in the sidebar: how many engines have an update. Read once the window has
// settled, again when the installed engines change or the person leaves the Engines page, and every
// few hours while the window stands open. A read that fails shows nothing.
import { useEffect, useState } from 'react';
import { useLocation } from 'react-router';

import { useApi, useAppState } from './AppContext';
import { ENGINES } from './routes';

const SETTLE_MS = 4000;
const AGAIN_MS = 6 * 60 * 60_000;

/** The engines with an update; 0 while nothing is known. */
export function useEngineUpdates(): number {
  const { engines } = useApi();
  const product = useAppState((state) => state.product);
  const installed = (product?.runtimes ?? []).map((runtime) => `${runtime.id}@${runtime.version}`).join(' ');
  const onPage = useLocation().pathname.startsWith(ENGINES.path);
  const [count, setCount] = useState(0);
  useEffect(() => {
    if (engines === undefined || product === null) return undefined;
    let gone = false;
    const read = async (): Promise<void> => {
      try {
        const { countUpdates } = await import('../screens/engines/updates');
        const found = await countUpdates(engines, product, Date.now());
        if (!gone) setCount(found);
      } catch {
        if (!gone) setCount(0);
      }
    };
    const first = window.setTimeout(() => void read(), SETTLE_MS);
    const again = window.setInterval(() => void read(), AGAIN_MS);
    return () => {
      gone = true;
      window.clearTimeout(first);
      window.clearInterval(again);
    };
    // The product snapshot moves with every job; what is counted moves with the installed engines.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [engines, installed, product === null, onPage]);
  return count;
}
