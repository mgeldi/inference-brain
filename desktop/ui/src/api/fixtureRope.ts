// The three words of a rope scaling for the fixture's two engines that take them (llama.cpp and
// Strata: `--rope-scaling`, `--rope-scale`, `--yarn-orig-ctx`), and the group they are lifted as:
// an edit of one of them moves the raw statements of all three into the profile, as the library
// does (`launch::lift`, "an edit of one field moves its whole group"). FIXTURE-ONLY.
import type { Known } from './fixtureExpert';

/** The rope knobs as the library's preview lists them (`wire/engine-previews.json`). */
export const ROPE_KNOBS: readonly Known[] = [
  { name: 'rope.scaling', knob: 'rope', takes: 'one of `none`, `linear`, `yarn`', flags: ['--rope-scaling'], fields: ['scaling'] },
  { name: 'rope.scale', knob: 'rope', takes: 'a decimal number of at least 1', flags: ['--rope-scale'], fields: ['scale'] },
  { name: 'rope.original_context', knob: 'rope', takes: 'a whole number of at least 0', flags: ['--yarn-orig-ctx'], fields: ['original_context'] },
];

/** The fields of the group. */
export const ROPE_GROUP: readonly string[] = ROPE_KNOBS.map((knob) => knob.name);

/** `fields` with the whole group added when any one of them is named. */
export function withGroup(fields: readonly string[]): readonly string[] {
  return fields.some((field) => ROPE_GROUP.includes(field)) ? [...new Set([...fields, ...ROPE_GROUP])] : fields;
}
