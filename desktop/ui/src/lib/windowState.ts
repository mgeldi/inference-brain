// The pause contract (DESIGN.md "Motion"): the shell writes <html data-window="hidden"> when the
// window is hidden, minimised or on another workspace, and every JavaScript loop reads that flag
// instead of `document.hidden`, which Hyprland does not set. This is the reading side; the
// writing side arrives with the app shell.
import { useSyncExternalStore } from 'react';

/** The attribute the shell sets on <html> while the window is hidden. */
export const WINDOW_ATTRIBUTE = 'data-window';

/** Whether the window is hidden according to the shell. */
export function isWindowHidden(root: Pick<HTMLElement, 'getAttribute'> = document.documentElement): boolean {
  return root.getAttribute(WINDOW_ATTRIBUTE) === 'hidden';
}

function subscribe(notify: () => void): () => void {
  const observer = new MutationObserver(notify);
  observer.observe(document.documentElement, { attributes: true, attributeFilter: [WINDOW_ATTRIBUTE] });
  return () => {
    observer.disconnect();
  };
}

/** True while the shell says the window is hidden; re-renders when that changes. */
export function useWindowHidden(): boolean {
  return useSyncExternalStore(subscribe, () => isWindowHidden(), () => false);
}
