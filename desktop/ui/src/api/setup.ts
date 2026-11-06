// What the setup wizard reads that the product snapshot does not carry: the read-only look for
// installs the machine already holds (`desktop::scan::existing_installs`, T-052 SET-002). The Rust
// half of a finding is `FoundInstall` and `InstallKind` of src/desktop/scan.rs.
//
// A finding is a place, never a copy: adoption reads it where it is, through the actions that
// already exist (`AdoptRuntime` for a program, `RegisterModel` for a model file). The scan lists
// folders, not files, so a models folder tells how many models are in it and nothing more.
//
// An optional slice of `IbApi`: the shell answers it with the command `scan_installs` (`tauriApi.ts`,
// T-09Q) and the fixture with its own, and a build that has neither leaves it out. The wizard works
// without it and says what it cannot tell. The reader is tolerant the way
// `schemas.ts` is and repeats its private helpers: a key that is missing reads as its default, a
// word this build does not know reads as `unknown`.
import { z } from 'zod';

const text = z
  .string()
  .nullish()
  .transform((value) => value ?? '');
const count = z
  .number()
  .nullish()
  .transform((value) => value ?? 0);

/** An `Option<T>` of the Rust types: absent and `null` both read as `null`. */
function maybe<T extends z.ZodType>(schema: T) {
  return schema.nullish().transform((value) => value ?? null);
}

/** A closed set of words: any other word is `unknown`. */
function word<const W extends readonly [string, ...string[]]>(words: W) {
  return z
    .string()
    .nullish()
    .transform((value): W[number] | 'unknown' => words.find((candidate) => candidate === value) ?? 'unknown');
}

/** `InstallKind::as_str` of src/desktop/scan.rs. */
export const INSTALL_KINDS = ['lm-studio-models', 'lm-studio-runtime', 'huggingface-cache', 'llama-server-path'] as const;

/** `FoundInstall` of src/desktop/scan.rs. */
export const FoundInstallSchema = z.object({
  kind: word(INSTALL_KINDS),
  /** The folder, build, repository or program that was found. Adoption reads it in place. */
  path: text,
  /** The engine that can serve what is there (`llama-cpp`), when the finding says so. */
  engine_hint: maybe(z.string()),
  /** Model files below `path`; a runtime has none of its own. */
  model_count: count,
  /** Their total size in bytes. */
  bytes: count,
});

export type FoundInstall = z.output<typeof FoundInstallSchema>;

/**
 * The scan method of `IbApi`: every finding of this machine, in one order (by kind, then by path).
 * An empty list is a machine with nothing to adopt, which is not a failure.
 */
export interface SetupApi {
  scan(): Promise<FoundInstall[]>;
}
