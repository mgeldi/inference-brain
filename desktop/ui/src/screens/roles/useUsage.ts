// The figures of the day the daemon counts (`api/roleUsage.ts`, T-09L): requests per role and the
// routed switches. Read by the page that draws them, again every ten seconds while the window is
// shown (the pause contract) and once after a role was written. `null` is "this daemon cannot say",
// and the screen then says so; it never shows a figure it made up.
import { useCallback, useEffect, useState } from 'react';

import type { RoleUsage } from '../../api/roleUsage';
import { useApi } from '../../app/AppContext';
import { visibleInterval } from '../../app/pause';

/** How often the day's figures are asked for again. */
export const USAGE_EVERY_MS = 10_000;

export interface Usage {
  /** `null` while the daemon has no document for it, or has not answered yet. */
  readonly value: RoleUsage | null;
  /** The daemon can be asked for these figures at all. */
  readonly known: boolean;
  readonly reload: () => void;
}

export function useUsage(enabled: boolean): Usage {
  const api = useApi();
  const source = api.roleUsage;
  const [value, setValue] = useState<RoleUsage | null>(null);
  const read = useCallback((): void => {
    if (source === undefined) return;
    source
      .today()
      .then(setValue)
      .catch(() => {
        setValue(null);
      });
  }, [source]);
  useEffect(() => {
    if (!enabled || source === undefined) return undefined;
    read();
    return visibleInterval(read, USAGE_EVERY_MS);
  }, [enabled, source, read]);
  return { value, known: source !== undefined, reload: read };
}
