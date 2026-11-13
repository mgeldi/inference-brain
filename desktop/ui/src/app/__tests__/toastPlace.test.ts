// WIN-212: a toast never covers the primary button of a dialog, a side panel or a model's page, all of
// which sit at the bottom right: the toasts stand at the top right of a dialog or a panel, and above
// the bar of the wizard and of a model's page, whose head holds its own actions at the top right.
import { describe, expect, it } from 'vitest';

import { modalOpenIn } from '../../lib/useModalOpen';
import { stopOver, toastPlace } from '../Toasts';

/** A root whose `querySelector` finds an element only for a selector that names `found`. */
function root(found: string | null): ParentNode {
  const lookup = { querySelector: (selector: string) => (found !== null && selector.includes(found) ? {} : null) };
  return lookup as unknown as ParentNode;
}

describe('where the toasts stand', () => {
  it('at the bottom right on a page, above the bar of the wizard and of a model page', () => {
    expect(toastPlace('/models', false, false)).toContain('bottom-6!');
    expect(toastPlace('/wizard', true, false)).toContain('bottom-24!');
    // At the top right they covered the page head's "Unload" (a click on it timed out).
    expect(toastPlace('/models/qwen', false, false)).toContain('bottom-24!');
  });

  it('at the top right while a dialog is open', () => {
    for (const place of [toastPlace('/models', false, true), toastPlace('/models/qwen', false, true), toastPlace('/wizard', true, true)]) {
      expect(place).toContain('top-');
      expect(place).toContain('bottom-auto!');
    }
  });

  it('lets the toast of a model stopped from outside go once a model runs again (WIN-246)', () => {
    // Seen stopped, then running: over.
    const stopped = stopOver(undefined, { state: 'crashed', process_generation: 4 });
    expect(stopped.over).toBe(false);
    expect(stopOver(stopped.seen, { state: 'running', process_generation: 5 }).over).toBe(true);
    // Raised beside the view that still runs the process that stopped: not over until it changes.
    const stale = stopOver(undefined, { state: 'running', process_generation: 4 });
    expect(stale.over).toBe(false);
    expect(stopOver(stale.seen, { state: 'running', process_generation: 4 }).over).toBe(false);
    // The window saw the restart only as running: another process is a model that runs again.
    expect(stopOver(stale.seen, { state: 'running', process_generation: 5 }).over).toBe(true);
  });

  it('reads an open dialog, an open alert dialog, and nothing else, as a modal layer', () => {
    expect(modalOpenIn(root('[role="dialog"][data-state="open"]'))).toBe(true);
    expect(modalOpenIn(root('[role="alertdialog"][data-state="open"]'))).toBe(true);
    expect(modalOpenIn(root(null))).toBe(false);
  });
});
