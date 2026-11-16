// How the engine of a model folder would get onto this PC, looked up once per engine with the same read-only
// action the engine step uses (`find_install_plan`: nothing is installed). The folder page words the engine
// line by the plan's kind: "built from source, a few minutes" only for a build of pinned source (Linux), a
// download with its size for an archive (Windows), and no claim at all until the plan is read or when it
// cannot be.
import { useEffect, useRef, useState } from 'react';

import { InstallPlanSchema } from '../../api/engines';
import { sourceOf } from '../engines/plan';
import { useRunAction } from '../models/jobs';
import type { EnginePlan } from './folder';

/** The plan of `backend`; `null` when no lookup is wanted (the engine is installed, or this is no folder). */
export function useEnginePlan(backend: string | null): EnginePlan | null {
  const run = useRunAction();
  const [found, setFound] = useState<{ readonly backend: string; readonly plan: EnginePlan } | null>(null);
  const asked = useRef(new Set<string>());
  useEffect(() => {
    if (backend === null || asked.current.has(backend)) return;
    asked.current.add(backend);
    void run({ action: 'find_install_plan', backend, variant: null }).then((outcome) => {
      const parsed = outcome.ok ? InstallPlanSchema.safeParse(outcome.result) : null;
      const plan: EnginePlan = parsed?.success === true ? { kind: sourceOf(parsed.data).kind, bytes: parsed.data.known_download_bytes } : { kind: 'unknown', bytes: null };
      setFound({ backend, plan });
    });
  }, [backend, run]);
  if (backend === null) return null;
  return found?.backend === backend ? found.plan : { kind: 'finding' };
}
