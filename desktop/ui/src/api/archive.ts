// The wire shape of the model card archive's answer: what `ArchiveModel` and `ArchiveModels` end
// with, as the job's `result` (`src/product/service/archiving.rs`: `archived_value` and the bulk
// form). The window reads the result for one number — `freed_bytes`, what the archive really deleted
// — because its own plan (the dialog's list) is an estimate of the row's file, and the service is the
// one that deletes. The kept files are read too, so the words of an archive can name what stayed for
// another card (D1) in the service's own count, not the window's.
//
// The reader is tolerant the way `schemas.ts` is: a key that is missing reads as its default, a key
// this build does not know is ignored, and a `kept` reason this build does not know reads as the word
// the service wrote (the window shows its own plan's reason, and the job's words stay for the log).
import { z } from 'zod';

const text = z
  .string()
  .nullish()
  .transform((value) => value ?? '');

/** A `Vec<T>`: absent and `null` read as the empty list. */
function list<T extends z.ZodType>(item: T) {
  return z
    .array(item)
    .nullish()
    .transform((value) => value ?? []);
}

/** One file of the row's artifact, as the result names it: `kept` is the reason it stayed. */
export const ArchiveFileSchema = z.object({
  path: text,
  bytes: z
    .number()
    .nullish()
    .transform((value) => value ?? 0),
  kept: text,
});

/** The result of `ArchiveModel` and `ArchiveModels`: the state written, and the files it touched. */
export const ArchiveResultSchema = z.object({
  archived: text,
  archived_at: text,
  freed_bytes: z
    .number()
    .nullish()
    .transform((value) => value ?? 0),
  deleted: list(ArchiveFileSchema),
  kept: list(ArchiveFileSchema),
});

export type ArchiveFile = z.output<typeof ArchiveFileSchema>;
export type ArchiveResult = z.output<typeof ArchiveResultSchema>;
