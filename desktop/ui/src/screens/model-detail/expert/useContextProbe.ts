// The context probe of a model, over what the daemon says and what the person asks. The state is the
// dashboard's (`context_probe`); asking is one of three typed actions of the product service, one job
// each, so a refusal comes back with the daemon's words. Every ask that names a model names the preset
// it is loaded with (`probePreset`). The hook keeps one thing of its own: which of its three asks is
// on its way, so that the buttons say so until the job ends.
import { useCallback, useMemo, useState } from 'react';

import { cancelAction, estimateAction, probePreset, readProbe, startAction, type ProbeProfile, type ProbeState } from '../../../api/contextProbe';
import { useAppState } from '../../../app/AppContext';
import { useRunAction } from '../../models/jobs';
import { estimateOf, probeView, type ProbeView } from './probe';
import type { ProbeEstimate } from '../../../api/contextProbe';

export type Asking = 'estimate' | 'start' | 'cancel';

export interface UseContextProbe {
  readonly state: ProbeState;
  readonly view: ProbeView;
  /** The estimate made for this model, when there is one. */
  readonly estimate: ProbeEstimate | null;
  /** The ask whose job has not ended. */
  readonly asking: Asking | null;
  /** The words of the last refusal: the daemon's, or empty when it said none; `null` when the last ask went through. */
  readonly refused: string | null;
  readonly estimateNow: () => Promise<void>;
  readonly startNow: (profile: ProbeProfile) => Promise<void>;
  readonly cancelNow: () => Promise<void>;
}

export function useContextProbe(modelKey: string): UseContextProbe {
  const run = useRunAction();
  const probe = useAppState((state) => state.dashboard?.context_probe ?? null);
  const runningModel = useAppState((state) => state.dashboard?.status.model ?? null);
  const runningPreset = useAppState((state) => state.dashboard?.status.preset ?? null);
  const catalogPreset = useAppState((state) => state.product?.catalog.settings.default_preset);
  const preset = probePreset(modelKey, { model: runningModel, preset: runningPreset }, catalogPreset);
  const state = useMemo(() => readProbe(probe), [probe]);
  const [asking, setAsking] = useState<Asking | null>(null);
  const [refused, setRefused] = useState<string | null>(null);

  const ask = useCallback(
    async (kind: Asking, action: Parameters<typeof run>[0]): Promise<void> => {
      setAsking(kind);
      setRefused(null);
      const outcome = await run(action);
      setAsking(null);
      if (!outcome.ok) setRefused(outcome.words);
    },
    [run],
  );

  return {
    state,
    view: probeView(state, modelKey),
    estimate: estimateOf(state, modelKey),
    asking,
    refused,
    estimateNow: () => ask('estimate', estimateAction(modelKey, preset)),
    startNow: (profile) => ask('start', startAction(modelKey, preset, profile)),
    cancelNow: () => ask('cancel', cancelAction()),
  };
}
