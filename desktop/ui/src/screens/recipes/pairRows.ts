// The library's recommendation as the rows of "Suitable for this PC" (models.html, under the legend),
// for a PC the tuning recipes have nothing for. The section read only `recipes/*.toml`, which ships
// examples and no measured recipe, so the installed app said "No tested suggestions are available yet"
// on a PC the recommendation had several pairs for (IQ3_S, IQ3_XXS, Unsloth, the llama.cpp models).
// The rows are the recommendation's own pairs, in its order: what its step offers on the purpose its
// link opens, "More engines" included, once each, and never a pair whose model is already on this PC.
// Pure: no React and no words.
import type { JobSnapshot, ModelRow, Pair, PurposeList } from '../../api';
import { OPENING_PURPOSE, choicesOf, engineGroupsOf } from '../wizard/pairs';
import { driversOf } from '../wizard/setupJob';

/** The separators of a path, either system's: the daemon serves the catalog's own spelling. */
const SEPARATORS = /[\\/]+/;

/** Whether `path` ends with the parts of `tail` (`org/repo/file.gguf`), part by part. */
function endsWith(path: string, tail: string): boolean {
  const parts = path.split(SEPARATORS);
  const wanted = tail.split(SEPARATORS);
  if (wanted.length > parts.length) return false;
  return wanted.every((part, at) => parts[parts.length - wanted.length + at] === part);
}

/**
 * Whether the catalog already has the pair's model: the library says so (`already_here`), or a row is
 * that repository's file: it names the repository and ends with the file, or its file stands where a
 * download of the repository puts it (a row registered from a file names no repository).
 */
export function isHere(pair: Pick<Pair, 'already_here' | 'repo' | 'file'>, rows: readonly Pick<ModelRow, 'file' | 'model_ref'>[]): boolean {
  if (pair.already_here !== null) return true;
  return rows.some((row) => (row.model_ref === pair.repo && endsWith(row.file, pair.file)) || endsWith(row.file, `${pair.repo}/${pair.file}`));
}

/**
 * The pairs the section shows: what the recommendation step offers on the purpose its link opens
 * (`OPENING_PURPOSE`), read the same way (`choicesOf`, then `engineGroupsOf`, "More engines"), once
 * each, none already here. The other purpose's pairs are the step's switch away: the section listed
 * them beside these, and its link led to a list without them (WIN-250).
 */
export function pairSuggestionsOf(lists: readonly PurposeList[], rows: readonly Pick<ModelRow, 'file' | 'model_ref'>[]): readonly Pair[] {
  const seen = new Set<string>();
  const shown: Pair[] = [];
  for (const list of lists.filter((candidate) => candidate.purpose === OPENING_PURPOSE)) {
    for (const pair of [...choicesOf(list), ...engineGroupsOf(list).flatMap((group) => group.pairs)]) {
      if (seen.has(pair.id) || isHere(pair, rows)) continue;
      seen.add(pair.id);
      shown.push(pair);
    }
  }
  return shown;
}

/**
 * The recommendation's pair of the catalog row `row`: the pair the library names the row for
 * (`already_here`), or the one whose repository's file the row is. Every list is read, the top, the
 * alternatives and the lists by engine; `null` when no pair is that model.
 */
export function pairOfRow(lists: readonly PurposeList[], row: Pick<ModelRow, 'key' | 'file' | 'model_ref'>): Pair | null {
  for (const list of lists) {
    const engines = (list.by_engine ?? []).flatMap((engine) => [engine.top, ...engine.alternatives]);
    const pairs = [...(list.top === null ? [] : [list.top]), ...list.alternatives, ...engines];
    const found = pairs.find((pair) => pair.already_here === row.key || (pair.already_here === null && isHere(pair, [row])));
    if (found !== undefined) return found;
  }
  return null;
}

/** The setup of `pair` that runs now, as the snapshot's driver job of that pair; `null` when none runs. */
export function runningSetupOf(pair: Pick<Pair, 'id'>, jobs: readonly JobSnapshot[]): JobSnapshot | null {
  return driversOf(jobs).find((job) => job.setup.pair === pair.id && (job.status === 'queued' || job.status === 'running')) ?? null;
}
