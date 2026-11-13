// Whether a modal layer (a dialog, an alert dialog or a side panel) is open in the window. The toasts
// read it to stand at the top while one is open: a dialog's footer, with its primary button, is at
// the bottom right, where the toasts stand otherwise (WIN-212).
import { useEffect, useState } from 'react';

const OPEN_MODAL = '[role="dialog"][data-state="open"], [role="alertdialog"][data-state="open"]';

/** Whether `root` holds an open modal layer. */
export function modalOpenIn(root: ParentNode): boolean {
  return root.querySelector(OPEN_MODAL) !== null;
}

/** Whether a modal layer is open now; follows the layers as they open and close. */
export function useModalOpen(): boolean {
  const [open, setOpen] = useState(() => typeof document !== 'undefined' && modalOpenIn(document));
  useEffect(() => {
    if (typeof MutationObserver === 'undefined') return undefined;
    const look = (): void => {
      setOpen(modalOpenIn(document));
    };
    const observer = new MutationObserver(look);
    observer.observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ['data-state'] });
    look();
    return () => {
      observer.disconnect();
    };
  }, []);
  return open;
}
