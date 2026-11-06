// The build the product would install for the engine of the chosen pair, looked up once per engine the
// way the engine step looks up its plans (`find_install_plan`): the recommendation says so when that
// build runs on the processor of a PC with a card, with the plan's own reason. Nothing is installed.
import { useEffect, useRef, useState } from 'react';

import type { BuildChoice, Pair, PairMachine } from '../../api';
import { useControl } from '../engines/control';
import { wantsPlan } from './pairs';

/** The build of the plan for the engine of `pair`, or `null` while it is looked up, when it is not worth looking up, and when it has none. */
export function usePlanBuild(pair: Pair | null, machine: PairMachine | null): BuildChoice | null {
  const { findPlan } = useControl();
  const [found, setFound] = useState<{ readonly backend: string; readonly build: BuildChoice | null } | null>(null);
  const asked = useRef(new Set<string>());
  const backend = wantsPlan(pair, machine) ? pair.backend : null;
  useEffect(() => {
    if (backend === null || asked.current.has(backend)) return;
    asked.current.add(backend);
    void findPlan(backend).then((result) => {
      setFound({ backend, build: result.ok ? (result.plan.build ?? null) : null });
    });
  }, [backend, findPlan]);
  return backend !== null && found?.backend === backend ? found.build : null;
}
