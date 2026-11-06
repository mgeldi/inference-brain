// The readers every tolerant wire document of the product builds on (`ranking.ts`, `pairs.ts`): a key
// that is missing, or `null` where the Rust type has no `Option`, reads as its default; a word of a
// closed set that this build does not know reads as `unknown`; one entry of a list that does not read
// is dropped instead of failing the whole document. `schemas.ts` and `recipes.ts` keep older private
// copies of some of them.
import { z } from 'zod';

/** A `String` of the Rust types: absent and `null` read as the empty string. */
export const text = z
  .string()
  .nullish()
  .transform((value) => value ?? '');
/** A number of the Rust types: absent and `null` read as zero. */
export const count = z
  .number()
  .nullish()
  .transform((value) => value ?? 0);
/** A `bool`: absent and `null` read as false. */
export const flag = z
  .boolean()
  .nullish()
  .transform((value) => value ?? false);

/** An `Option<T>`: absent and `null` both read as `null`. */
export function maybe<T extends z.ZodType>(schema: T) {
  return schema.nullish().transform((value) => value ?? null);
}

/** A `Vec<T>`: absent and `null` read as the empty list. */
export function list<T extends z.ZodType>(item: T) {
  return z
    .array(item)
    .nullish()
    .transform((value) => value ?? []);
}

/**
 * A `Vec<T>` whose entries are read one by one: an entry that does not read is dropped, so that one
 * malformed entry never fails the whole product snapshot.
 */
export function tolerantList<T extends z.ZodType>(item: T) {
  return z.unknown().optional().transform((entries): z.output<T>[] =>
    (Array.isArray(entries) ? (entries as unknown[]) : []).flatMap((entry) => {
      const read = item.safeParse(entry);
      return read.success ? [read.data] : [];
    }),
  );
}

/** A closed set of words: any other word, and an absent one, reads as `unknown`. */
export function word<const W extends readonly [string, ...string[]]>(words: W) {
  return z
    .string()
    .nullish()
    .transform((value): W[number] | 'unknown' => words.find((candidate) => candidate === value) ?? 'unknown');
}

