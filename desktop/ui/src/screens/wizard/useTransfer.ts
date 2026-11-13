// The rate of a download as the snapshots show it (`transfer.ts`): each new byte count is a sample with
// the time the window saw it. A new `key` (another job, another part, another stage) starts over.
import { useEffect, useState } from 'react';

import { transferOf, withSample, type Sample, type Transfer } from './transfer';

export function useTransfer(key: string | null, bytes: number, total: number | null): Transfer | null {
  const [seen, setSeen] = useState<{ readonly key: string | null; readonly samples: readonly Sample[] }>({ key: null, samples: [] });
  useEffect(() => {
    if (key === null) return;
    const sample = { at: performance.now(), bytes };
    setSeen((before) => ({ key, samples: withSample(before.key === key ? before.samples : [], sample) }));
  }, [key, bytes]);
  return key !== null && seen.key === key ? transferOf(seen.samples, total) : null;
}
