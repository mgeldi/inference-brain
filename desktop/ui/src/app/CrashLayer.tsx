// The window's one crash dialog, mounted once beside the toasts. The dialog is a chunk of its own:
// it loads when a person asks why a model stopped, which keeps the window's first paint inside the
// initial-JavaScript budget (`tools/audit-config.json`). Every surface — the toast of a model stopped
// outside, the start page's failed sentence, an Activity crash row — opens it through the store
// (`show-crash`), so there is never a second copy and no screen holds its state.
import { Suspense, lazy } from 'react';

import { useApi, useAppState, useDashboard, useStore } from './AppContext';
import { crashAccessOf, crashFixOf, crashModelNameOf } from './crashGate';

const CrashDialog = lazy(async () => {
  const module = await import('../components/domain/CrashDialog');
  return { default: module.CrashDialog };
});

/** The crash dialog of the folder the window asked for, or nothing while no surface asks. */
export function CrashLayer() {
  const api = useApi();
  const store = useStore();
  const dashboard = useDashboard('models', 'status');
  const path = useAppState((state) => state.crash);
  // The reader and the way to the folder, asked of the shell that answers now: a window whose shell
  // cannot read a crash folder has nothing to show, and its surfaces offer no "Why?" either.
  const access = crashAccessOf(dashboard, api);
  if (path === null || access === null) return null;
  const fix = crashFixOf(dashboard, path);
  return (
    <Suspense fallback={null}>
      <CrashDialog
        open
        onOpenChange={(open: boolean): void => {
          if (!open) store.dispatch({ kind: 'hide-crash' });
        }}
        path={path}
        model={crashModelNameOf(dashboard)}
        reader={access.read}
        openFolder={access.open}
        fix={
          fix === null
            ? null
            : {
                tokens: fix.tokens,
                start: async () => (await import('../screens/preflight/contextFix')).startWithContext(api, store, fix.model, fix.tokens),
              }
        }
      />
    </Suspense>
  );
}
