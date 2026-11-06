// "Set as default" on a row: sends the action and says how it ended in a toast. The default model
// has no dialog (it is one reversible click), so the toast is the only word: the new default's name,
// or the daemon's own reason why it stayed as it was.
import { useCallback } from 'react';

import { useStore } from '../../app/AppContext';
import type { ModelItem } from './items';
import { useRunAction } from './jobs';
import { setDefaultAction } from './setDefault';

export function useSetDefault(): (item: ModelItem) => void {
  const store = useStore();
  const run = useRunAction();
  return useCallback(
    (item) => {
      void run(setDefaultAction(item)).then((outcome) => {
        store.dispatch({
          kind: 'toast',
          toast: outcome.ok
            ? { kind: 'good', title: 'models.default.done', values: { model: item.name } }
            : {
                kind: 'bad',
                title: 'models.default.failed',
                description: outcome.words === '' ? 'models.refused.none' : 'models.refused.reason',
                values: { reason: outcome.words },
              },
        });
      });
    },
    [run, store],
  );
}
