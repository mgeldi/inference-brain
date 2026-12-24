// The one plain-language line of the crash dialog is decided here: the lines the backend wrote, read
// for a cause this build knows. A cause is a phrase inside one line, read without regard to case:
// the same words split over two lines say nothing, and neither do the words turned around. Where
// several lines speak, the first of them in the file's own order decides, so the same lines always
// come to the same sentence.

/** A cause the window has words for. */
export type CrashCause = 'mtp' | 'oom' | 'architecture';

/** The words that name each cause, in the order they are read on one line. Lower-case; a line is read lower-cased. */
const CAUSES: readonly { readonly cause: CrashCause; readonly words: readonly string[] }[] = [
  { cause: 'mtp', words: ['does not contain mtp layers'] },
  { cause: 'oom', words: ['out of memory', 'cudamalloc failed', 'lower --max-context'] },
  { cause: 'architecture', words: ['unknown model architecture', 'unknown type'] },
];

/** The cause of a crash, read from the lines the backend wrote, or `null` for lines that name none. */
export function crashCauseOf(lines: readonly string[]): CrashCause | null {
  for (const line of lines) {
    const text = line.toLowerCase();
    for (const entry of CAUSES) {
      if (entry.words.some((word) => text.includes(word))) return entry.cause;
    }
  }
  return null;
}
