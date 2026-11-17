import { createContext, useContext, useEffect, useRef, useState, useSyncExternalStore } from 'react';
import type { ReactNode } from 'react';

import type { Dashboard, IbApi } from '../api';
import type { LiveState } from './liveState';
import { shared } from '../lib/share';
import { liveOf, partsOf, type DashboardParts, type LiveHeld, type LiveOptions } from './parts';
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

/**
 * A value worked out of the state, which is the same object while it holds the same values: `select`
 * may build a new object on every call (a figure with its parts, a list of rows), and the component
 * renders when what it says changes, not when something else of the state did (`lib/share.ts`).
 */
export function useSharedState<T>(select: (state: AppState) => T): T {
  const { store } = useApp();
  const held = useRef<{ readonly seen: AppState; readonly value: T } | null>(null);
  return useSyncExternalStore(store.subscribe, () => {
    const state = store.getState();
    const before = held.current;
    if (before?.seen === state) return before.value;
    const value = shared(before?.value, select(state));
    held.current = { seen: state, value };
    return value;
  });
}

/**
 * The dashboard, as far as `parts` name it: the same object until one of those top-level parts
 * changes, so a component renders for what it reads and not for every tick (the store keeps a part
 * that did not change as the same object, `lib/share.ts`). Typed as a `Pick`: reading a part that
 * was not named does not compile. `null` before the first dashboard.
 *
 * ```ts
 * const served = useDashboard('models', 'status');
 * ```
 */
export function useDashboard<K extends keyof Dashboard>(...parts: readonly K[]): DashboardParts<K> | null {
  const { store } = useApp();
  const held = useRef<DashboardParts<K> | null>(null);
  return useSyncExternalStore(store.subscribe, () => {
    held.current = partsOf(held.current, store.getState().dashboard, parts);
    return held.current;
  });
}

/**
 * The app's one state (`liveStateOf`) as a screen reads it, the same object while it says the same:
 * a tick that moves the GPU's figures but not what the state tells renders nothing that reads only this.
 */
export function useLive(options: LiveOptions = {}): LiveState {
  const { store } = useApp();
  const held = useRef<LiveHeld | null>(null);
  return useSyncExternalStore(store.subscribe, () => {
    held.current = liveOf(held.current, store.getState(), options);
    return held.current.live;
  });
}
