// Puts a plain, non-secret text (an address, a path) on the clipboard from the page. The gateway
// key never comes this way: the shell writes it to the clipboard itself (`token_copy`). The
// asynchronous clipboard API first; a hidden text field and the old command where a webview does
// not offer it (an insecure context, a missing permission).

/** Copies `text`. Throws when neither way works, so that a copy button shows no confirmation. */
export async function copyText(text: string): Promise<void> {
  if (typeof navigator.clipboard === 'object') {
    try {
      await navigator.clipboard.writeText(text);
      return;
    } catch {
      // Falls through to the command below.
    }
  }
  const field = document.createElement('textarea');
  field.value = text;
  field.setAttribute('readonly', '');
  field.setAttribute('aria-hidden', 'true');
  field.style.position = 'fixed';
  field.style.opacity = '0';
  field.style.pointerEvents = 'none';
  const holder = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  document.body.appendChild(field);
  field.select();
  // eslint-disable-next-line @typescript-eslint/no-deprecated -- the only way to copy where the asynchronous clipboard is not offered
  const done = document.execCommand('copy');
  field.remove();
  holder?.focus();
  if (!done) throw new Error('The clipboard did not take the text.');
}
