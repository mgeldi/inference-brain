// The pages whose code is not in the window's first script: each loads when it is first opened, or
// before that, once the window has painted and has nothing else to do (`warmPages`). So the first
// paint stays inside the initial-JavaScript budget (tools/audit-config.json), and the first click on a
// page waits for no code. A page that is loaded is drawn at once: `lazy` alone would suspend for it
// all the same, and React holds what follows a fallback back for up to 300 ms.
import { lazy, useState, type ComponentType } from 'react';

/** A part of the window whose code loads apart from the first script. */
export interface LoadedApart<P extends object> {
  readonly View: ComponentType<P>;
  /** Loads the code; a module is loaded once, whoever asks first. */
  readonly load: () => Promise<unknown>;
}

/** The part that `load` brings. `View` suspends only while its code is not here. */
export function loadedApart<P extends object>(load: () => Promise<ComponentType<P>>): LoadedApart<P> {
  let ready: ComponentType<P> | null = null;
  const loadOnce = async (): Promise<{ default: ComponentType<P> }> => {
    ready = await load();
    return { default: ready };
  };
  const Waiting = lazy(loadOnce) as unknown as ComponentType<P>;
  function View(props: P) {
    // Chosen once per mount: a page that is on screen is never swapped for its own copy.
    const [Shown] = useState<ComponentType<P>>(() => ready ?? Waiting);
    return <Shown {...props} />;
  }
  return { View, load: loadOnce };
}

export const PAGES = {
  activity: loadedApart(async () => (await import('../screens/activity/Activity')).Activity),
  modelDetail: loadedApart(async () => (await import('../screens/model-detail/ModelDetail')).ModelDetail),
  settings: loadedApart(async () => (await import('../screens/settings/Settings')).Settings),
  engines: loadedApart(async () => (await import('../screens/engines/EnginesScreen')).EnginesScreen),
  palette: loadedApart(async () => (await import('./Palette')).Palette),
  energy: loadedApart(async () => (await import('../screens/energy/EnergyScreen')).EnergyScreen),
  roles: loadedApart(async () => (await import('../screens/roles/RolesScreen')).RolesScreen),
  engineModels: loadedApart(async () => (await import('../screens/engines/EngineModelsScreen')).EngineModelsScreen),
} as const;

/** How long after the first paint the pages are fetched: the start's own reads come first. */
const SETTLE_MS = 1500;

/** Runs `task` when the window has nothing to do; WebKit has no idle callback, so soon after there. */
function whenIdle(task: () => void): void {
  if (typeof window.requestIdleCallback === 'function') window.requestIdleCallback(task, { timeout: 3000 });
  else window.setTimeout(task, 100);
}

/** Loads the pages one after another in idle moments; the answer stops it. A page whose code fails to
 * load here is asked again, and reported, when a person opens it. */
export function warmPages(pages: readonly { readonly load: () => Promise<unknown> }[] = Object.values(PAGES)): () => void {
  let stopped = false;
  const next = (index: number): void => {
    const page = pages[index];
    if (stopped || page === undefined) return;
    whenIdle(() => {
      if (stopped) return;
      page.load().catch(() => undefined).finally(() => { next(index + 1); });
    });
  };
  const timer = window.setTimeout(() => { next(0); }, SETTLE_MS);
  return () => {
    stopped = true;
    window.clearTimeout(timer);
  };
}
