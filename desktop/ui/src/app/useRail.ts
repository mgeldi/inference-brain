import { useSyncExternalStore } from 'react';

/** Below this width the sidebar is a 56 px rail of icons (design-system.md "Breakpoints"). */
export const RAIL_QUERY = '(max-width: 959px)';

function subscribe(notify: () => void): () => void {
  const query = window.matchMedia(RAIL_QUERY);
  query.addEventListener('change', notify);
  return () => {
    query.removeEventListener('change', notify);
  };
}

/** True while the sidebar is the icon rail; the labels then move into tooltips. */
export function useRail(): boolean {
  return useSyncExternalStore(subscribe, () => window.matchMedia(RAIL_QUERY).matches, () => false);
}
