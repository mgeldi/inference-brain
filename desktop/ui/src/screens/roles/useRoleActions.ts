// What the Roles screen asks of the product service: set a role, clear a role. Each is the action
// that exists for it (`roles.ts`), run as a job and followed to its end through the settings
// screen's runner; the words of a refusal are the service's own and go back to the field that asked.
// A role is written to the user's own catalog and never to the shared one; this file writes no
// file. The end of a job is the next snapshot the shell pushes, so the table moves by itself.
import { useCallback } from 'react';

import { clearRoleAction, setRoleAction } from '../../api/roles';
import type { ProductAction } from '../../api';
import { useStore } from '../../app/AppContext';
import { useRunAction } from '../settings/useAction';
import type { Draft } from './model';

/** What became of a write: it went through, or the words the service refused with (`null` when it said none). */
export interface WriteOutcome {
  readonly ok: boolean;
  readonly words: string | null;
}

export interface RoleActions {
  /** Sets `draft` as a role of the user's catalog. */
  readonly save: (draft: Draft) => Promise<WriteOutcome>;
  /** Clears the role `name` from the user's catalog. */
  readonly clear: (name: string) => Promise<WriteOutcome>;
}

/** The action that sets `draft`: a name, the catalog key of its model and the mode, or `null` for none. */
export function saveAction(draft: Draft): ProductAction {
  return setRoleAction(draft.name, draft.model, draft.mode);
}

/** The action that clears the role `name`. */
export function clearAction(name: string): ProductAction {
  return clearRoleAction(name);
}

export function useRoleActions(): RoleActions {
  const run = useRunAction();
  const store = useStore();
  const toast = useCallback(
    (title: 'roles.toast.saved' | 'roles.toast.cleared', name: string, description?: 'roles.toast.savedBody') => {
      store.dispatch({ kind: 'toast', toast: { kind: 'good', title, values: { name }, ...(description === undefined ? {} : { description }) } });
    },
    [store],
  );
  const save = useCallback(
    async (draft: Draft): Promise<WriteOutcome> => {
      const outcome = await run(saveAction(draft));
      if (outcome.ok) toast('roles.toast.saved', draft.name, 'roles.toast.savedBody');
      return { ok: outcome.ok, words: outcome.message };
    },
    [run, toast],
  );
  const clear = useCallback(
    async (name: string): Promise<WriteOutcome> => {
      const outcome = await run(clearAction(name));
      if (outcome.ok) toast('roles.toast.cleared', name);
      return { ok: outcome.ok, words: outcome.message };
    },
    [run, toast],
  );
  return { save, clear };
}
