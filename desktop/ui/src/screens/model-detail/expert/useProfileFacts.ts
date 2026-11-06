// The facts of the model file and the engine build behind the options of the typed profile
// (`api/expert.ts`). A daemon that cannot say has none: the rows then offer what they know and say
// what they cannot tell. Read for the model on the page — by `useModelDetail`, which hands it to
// the Expert rows and to the Simple view, whose presets and thinking choice are built on it (the
// MTP head, the thinking of the template). The file does not change while the page is open; the
// build behind the read does when the person moves the row to another engine (UI8), so the read is
// keyed by the engine words and taken again when they move.
import { useEffect, useState } from 'react';

import type { ProfileFacts } from '../../../api/expert';
import { useApi } from '../../../app/AppContext';

export interface Facts {
  /** The daemon can say (`api.expert` exists), even before it has answered. */
  readonly known: boolean;
  readonly facts: ProfileFacts | null;
}

export function useProfileFacts(modelKey: string, engineKey: string): Facts {
  const api = useApi();
  const expert = api.expert;
  const key = `${modelKey} ${engineKey}`;
  const [read, setRead] = useState<{ readonly key: string; readonly facts: ProfileFacts | null } | null>(null);

  useEffect(() => {
    if (expert === undefined) return undefined;
    let current = true;
    expert.facts(modelKey).then(
      (facts) => {
        if (current) setRead({ key, facts });
      },
      () => {
        if (current) setRead({ key, facts: null });
      },
    );
    return () => {
      current = false;
    };
    // The engine words ask for the read again; the daemon reads the row as the catalog has it now.
  }, [expert, modelKey, key]);

  return { known: expert !== undefined, facts: read?.key === key ? read.facts : null };
}
