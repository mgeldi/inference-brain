// The head of a download in view: its title (the quant, the file, or a folder's name) over its repository.
// The title takes the focus when the view appears, so that a screen reader says what began.
import { useFocusOnMount } from './useFocusOnMount';

/** The download's title (the quant, the file, or a folder's name) over its repository. */
export function Head({ title, repo }: { readonly title: string; readonly repo: string }) {
  const heading = useFocusOnMount<HTMLHeadingElement>();
  return (
    <header className="grid gap-0.5">
      <h3 ref={heading} tabIndex={-1} className="m-0 text-lg font-semibold outline-none [overflow-wrap:anywhere]">
        {title}
      </h3>
      <span className="font-mono text-code text-fg-3 [overflow-wrap:anywhere]">{repo}</span>
    </header>
  );
}
