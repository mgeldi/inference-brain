// "Remove" on a row: which row the dialog is about, and the removal itself. The product service answers
// with a job; its end decides whether the dialog closes (the toast says what was done) or stays open with
// the reason.
import { useCallback, useState } from 'react';

import { useStore } from '../../app/AppContext';
import type { ModelItem } from './items';
import { useRunAction, type Outcome } from './jobs';
import { menuButtonOf } from './ModelMenu';
import { catalogArgsOf, removeAction } from './remove';

export interface RemoveModel {
  /** The row whose dialog is open. */
  readonly removing: ModelItem | null;
  readonly ask: (item: ModelItem) => void;
  readonly close: () => void;
  readonly remove: (item: ModelItem, deleteFile: boolean) => Promise<Outcome>;
  /** Where the focus goes when the dialog of row `key` closes: the menu of the row if the row is still there, else the page. */
  readonly restoreFocus: (key: string) => (event: Event) => void;
}

export function useRemoveModel(): RemoveModel {
  const store = useStore();
  const run = useRunAction();
  const [removing, setRemoving] = useState<ModelItem | null>(null);

  const ask = useCallback((item: ModelItem): void => {
    setRemoving(item);
  }, []);
  const close = useCallback((): void => {
    setRemoving(null);
  }, []);
  const remove = useCallback(
    async (item: ModelItem, deleteFile: boolean): Promise<Outcome> => {
      const outcome = await run(removeAction(item, deleteFile, catalogArgsOf(store.getState().product, item.key)));
      if (outcome.ok) {
        store.dispatch({
          kind: 'toast',
          toast: {
            kind: 'good',
            title: 'models.remove.done',
            values: { model: item.name },
            ...(deleteFile ? { description: item.row.artifact_available ? ('models.remove.doneFile' as const) : ('models.remove.doneLeftovers' as const) } : {}),
          },
        });
      }
      return outcome;
    },
    [run, store],
  );
  const restoreFocus = useCallback((key: string) => {
    return (event: Event): void => {
      event.preventDefault();
      (menuButtonOf(key) ?? document.querySelector<HTMLElement>('main button'))?.focus();
    };
  }, []);
  return { removing, ask, close, remove, restoreFocus };
}
