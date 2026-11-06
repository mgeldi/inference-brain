// The prices of the page's options, as the shell answers them: one call for the whole list, on the
// same rest as the preview, with the answer that belongs to the list as it is now (an answer that
// arrives late for an older list is dropped) and the last answer kept while the next one is on its
// way, so no chip blinks. The page builds the list from the options it draws; the library prices
// them from one read of the catalog and one of the model file.
import { useEffect, useMemo, useRef, useState } from 'react';

import type { CostCandidate, CostOption, CostPreview } from '../../api/costs';
import { useApi } from '../../app/AppContext';
import { BROWSER_TIMERS, PREVIEW_DEBOUNCE_MS, debounced } from './debounce';

export interface CostPrices {
  /** The price of each option the shell answered, by the id the page asked it with. */
  readonly prices: ReadonlyMap<string, CostOption>;
  /** A list is being asked for, or is on its way. */
  readonly pending: boolean;
  /** Whether this shell can price options at all: an older shell cannot, and says nothing. */
  readonly known: boolean;
}

const NONE: CostPrices = { prices: new Map<string, CostOption>(), pending: false, known: false };

/**
 * The prices of `candidates` for `modelKey`. `refreshKey` changes when what the prices read has
 * changed (the catalog row, the model that runs). `enabled` false asks for nothing and keeps what
 * was answered.
 */
export function useOptionCosts(
  modelKey: string,
  candidates: readonly CostCandidate[],
  refreshKey: string,
  enabled = true,
): CostPrices {
  const api = useApi();
  // The door is read when a list is sent, not kept as a dependency: a shell may hand out a new slice
  // of itself on every access, and a hook that follows that identity asks for ever.
  const [state, setState] = useState<CostPrices>(api.costs === undefined ? NONE : { ...NONE, pending: true, known: true });
  const sequence = useRef(0);
  const signature = JSON.stringify(candidates);
  const latest = useRef(candidates);
  latest.current = candidates;

  const ask = useMemo(
    () =>
      debounced<readonly CostCandidate[]>(
        (wanted) => {
          const costs = api.costs;
          if (costs === undefined) return;
          sequence.current += 1;
          const mine = sequence.current;
          setState((before) => ({ ...before, pending: true, known: true }));
          let asked: Promise<CostPreview>;
          try {
            asked = costs.costs(modelKey, wanted);
          } catch (refused) {
            // A shell that refuses at the door refuses like an answer, not like a crash: the chips
            // keep their dashes and the memory card beside the page carries the reason.
            console.debug('the option prices were refused', refused);
            setState((before) => ({ ...before, pending: false }));
            return;
          }
          asked
            .then(
              (preview: CostPreview) => {
                if (mine === sequence.current) setState({ prices: new Map(preview.options.map((option) => [option.id, option])), pending: false, known: true });
              },
              () => {
                // Nothing to show for a refusal: the chips keep their dashes, and the memory card
                // beside the page is the figure that carries the reason.
                if (mine === sequence.current) setState((before) => ({ ...before, pending: false }));
              },
            );
        },
        PREVIEW_DEBOUNCE_MS,
        BROWSER_TIMERS,
      ),
    [api, modelKey],
  );

  useEffect(() => {
    if (!enabled || api.costs === undefined) return undefined;
    ask.ask(latest.current);
    if (candidates.length === 0) ask.flush();
    return () => {
      ask.cancel();
    };
    // The signature is the list: a control that changes an option asks again, one that does not, does not.
  }, [ask, api, signature, refreshKey, enabled, candidates.length]);

  useEffect(
    () => () => {
      // A page that is left answers nothing: the next answer to arrive is dropped.
      sequence.current += 1;
    },
    [],
  );

  return state;
}
