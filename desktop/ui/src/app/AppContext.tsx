import { createContext, useContext, useEffect, useState, useSyncExternalStore } from 'react';
import type { ReactNode } from 'react';

import type { IbApi } from '../api';
import { createStore, type AppState, type AppStore } from './store';

interface AppContextValue {
  readonly api: IbApi;
  readonly store: AppStore;
}

const Context = createContext<AppContextValue | null>(null);

/** Creates the store over `api`, starts it while the tree is mounted, and hands both down. */
export function AppProvider({ api, children }: { readonly api: IbApi; readonly children: ReactNode }) {
  const [value] = useState<AppContextValue>(() => ({ api, store: createStore(api) }));
  useEffect(() => value.store.start(), [value]);
  return <Context.Provider value={value}>{children}</Context.Provider>;
}

function useApp(): AppContextValue {
  const value = useContext(Context);
  if (value === null) throw new Error('the app context is missing: render inside <AppProvider>');
  return value;
}

/** The shell's side of the window: commands and nothing else. */
export function useApi(): IbApi {
  return useApp().api;
}

export function useStore(): AppStore {
  return useApp().store;
}

/**
 * One slice of the state. `select` must return a value that is the same object while nothing it
 * reads has changed (a field, not a new object), or the component renders on every change.
 */
export function useAppState<T>(select: (state: AppState) => T): T {
  const { store } = useApp();
  return useSyncExternalStore(store.subscribe, () => select(store.getState()));
}
