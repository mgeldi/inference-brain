// The ways out of a refused start, worked out when the modal opens for a measuring. They are asked
// for once per refusal (the previews are a round trip each), and what arrives for an older refusal
// is dropped. The catalog and the daemon's state are read when the work starts, not followed: the
// answer is about the moment the check measured.
import { useEffect, useState } from 'react';

import { useApi, useStore } from '../../app/AppContext';
import type { Session } from './startFlow';
import { computeWays, type Ways } from './ways';

/** The ways out for `session`, or `null` while they are being worked out. */
export function useWays(session: Session): Ways | null {
  const api = useApi();
  const store = useStore();
  const [answer, setAnswer] = useState<{ readonly id: number; readonly ways: Ways } | null>(null);
  const { id } = session;
  const model = session.request.model;
  const facts = session.block.facts;
  useEffect(() => {
    let stale = false;
    const { dashboard, product } = store.getState();
    const row = dashboard?.models.models.find((candidate) => candidate.key === model) ?? null;
    void computeWays(api, { modelKey: model, facts, product, row }, () => stale).then((ways) => {
      if (!stale) setAnswer({ id, ways });
    });
    return () => {
      stale = true;
    };
  }, [api, store, id, model, facts]);
  return answer?.id === id ? answer.ways : null;
}
