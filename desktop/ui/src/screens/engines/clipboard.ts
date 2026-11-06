// Copying text the person asked for (a command, a path, the steps): the page's own clipboard, from a
// click. The gateway token never goes through here; it has its own door in the shell.

/** Writes `text` to the clipboard; throws when the page may not (the caller shows no confirmation then). */
export async function copyText(text: string): Promise<void> {
  await navigator.clipboard.writeText(text);
}
