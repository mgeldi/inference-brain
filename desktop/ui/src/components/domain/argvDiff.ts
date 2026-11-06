// The arguments of a launch as the parts the command preview draws, with the occurrences a lift
// takes out marked. Pure, apart from the dialog so that a test can pin it.
import type { CommandPart } from './CommandPreview';

/**
 * `tokens` as plain parts, each occurrence in `lifted` (an option and its value, joined by a space)
 * as one struck part. An entry matches the first run of tokens that spells it and is not taken yet.
 */
export function argvParts(tokens: readonly string[], lifted: readonly string[]): readonly CommandPart[] {
  const taken = new Array<boolean>(tokens.length).fill(false);
  const starts = new Map<number, string[]>();
  for (const entry of lifted) {
    const words = entry.split(' ');
    for (let start = 0; start + words.length <= tokens.length; start += 1) {
      const free = words.every((word, offset) => tokens[start + offset] === word && taken[start + offset] === false);
      if (!free) continue;
      words.forEach((_, offset) => {
        taken[start + offset] = true;
      });
      starts.set(start, words);
      break;
    }
  }
  const parts: CommandPart[] = [];
  for (let at = 0; at < tokens.length; ) {
    const run = starts.get(at);
    if (run !== undefined) {
      parts.push({ kind: 'replaced', text: run.join(' ') });
      at += run.length;
    } else {
      parts.push({ kind: 'plain', text: tokens[at] ?? '' });
      at += 1;
    }
  }
  return parts;
}
