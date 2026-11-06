// The two live regions of the window (design-system.md "Accessibility"): one polite, for state
// changes and "copied", and one assertive, for failures. Both are hidden from sight. The same
// words said twice must be heard twice, so a repeat changes the text by one invisible character.
import { useAppState } from './AppContext';

const NO_BREAK_SPACE = ' ';

function said(seq: number, text: string): string {
  return text === '' || seq % 2 === 0 ? text : `${text}${NO_BREAK_SPACE}`;
}

/** The regions; render them once, near the root. */
export function LiveRegions() {
  const polite = useAppState((state) => state.polite);
  const assertive = useAppState((state) => state.assertive);
  return (
    <>
      <div role="status" aria-live="polite" aria-atomic="true" className="sr-only">
        {said(polite.seq, polite.text)}
      </div>
      <div role="alert" aria-live="assertive" aria-atomic="true" className="sr-only">
        {said(assertive.seq, assertive.text)}
      </div>
    </>
  );
}
