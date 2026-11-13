// WIN-212: a toast never covers the primary button of a dialog, a side panel or a model's page, all of
// which sit at the bottom right: the toasts stand at the top right then.
import { describe, expect, it } from 'vitest';

import { modalOpenIn } from '../../lib/useModalOpen';
import { toastPlace } from '../Toasts';

/** A root whose `querySelector` finds an element only for a selector that names `found`. */
function root(found: string | null): ParentNode {
  const lookup = { querySelector: (selector: string) => (found !== null && selector.includes(found) ? {} : null) };
  return lookup as unknown as ParentNode;
}

describe('where the toasts stand', () => {
  it('at the bottom right on a page, above the wizard bar in the wizard', () => {
    expect(toastPlace('/models', false, false)).toContain('bottom-6!');
    expect(toastPlace('/wizard', true, false)).toContain('bottom-24!');
  });

  it('at the top right while a dialog is open, and on a model page', () => {
    for (const place of [toastPlace('/models', false, true), toastPlace('/models/qwen', false, false), toastPlace('/wizard', true, true)]) {
      expect(place).toContain('top-');
      expect(place).toContain('bottom-auto!');
    }
  });

  it('reads an open dialog, an open alert dialog, and nothing else, as a modal layer', () => {
    expect(modalOpenIn(root('[role="dialog"][data-state="open"]'))).toBe(true);
    expect(modalOpenIn(root('[role="alertdialog"][data-state="open"]'))).toBe(true);
    expect(modalOpenIn(root(null))).toBe(false);
  });
});
