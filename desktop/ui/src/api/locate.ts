// Where the server program of an engine is in a folder a person picked, and which version it reads
// as (`product::locate_runtime` of the library). Adopting an engine that is already on the PC starts
// with its folder, not with the path of a file nobody knows: the library looks for the program by
// what the engine's adapter declares, runs the program it finds once to read its version (only a file
// with the engine's own program name, inside the folder, and not while a model runs), and writes nothing.
//
// An optional slice of `IbApi`: the shell answers it with the command `locate_runtime`
// (`tauriApi.ts`) and the fixture with its own (`fixtureEngines.ts`); a build that has neither
// leaves it out, and the adopt dialog then asks for the program file itself and says nothing of
// the version. The wire is the library's: `api/wire/locate.json` is written by the Rust types
// (`locate_runtime_wire_tests`) and `__tests__/locateWire.test.ts` reads it with the schema below.
// The reader is tolerant like `schemas.ts` and repeats its private helpers: a key that is missing
// reads as its default, a word this build does not know reads as `unknown`.
import { z } from 'zod';

const text = z
  .string()
  .nullish()
  .transform((value) => value ?? '');
const flag = z
  .boolean()
  .nullish()
  .transform((value) => value ?? false);

/** An `Option<T>` of the Rust types: absent and `null` both read as `null`. */
function maybe<T extends z.ZodType>(schema: T) {
  return schema.nullish().transform((value) => value ?? null);
}

/** A `Vec<T>`: absent and `null` read as the empty list. */
function list<T extends z.ZodType>(item: T) {
  return z
    .array(item)
    .nullish()
    .transform((value) => value ?? []);
}

/** What was picked (`Picked` of src/product/locate_runtime.rs): a word this build does not know reads as `unknown`. */
export const PICKED = ['folder', 'file'] as const;

/** What the engine's program is (`Expects` of src/product/locate_runtime.rs): a file, or a Python environment with the engine in it. */
export const EXPECTS = ['program', 'environment'] as const;

/** One server program the library found. */
export const RuntimeCandidateSchema = z.object({
  /** The program, as a registration names it. */
  program: text,
  /** The runtime directory the registration keeps (the engine's adapter says which folder it is). */
  runtime_dir: text,
  /** What the program printed for its version, in the words of the list (`b11960`); `null` when it was not read. */
  version: maybe(z.string()),
});

export const LocatedRuntimeSchema = z.object({
  /** The folder or file that was picked. */
  path: text,
  picked: z
    .string()
    .nullish()
    .transform((value): (typeof PICKED)[number] | 'unknown' => PICKED.find((candidate) => candidate === value) ?? 'unknown'),
  /** What the engine's program is, so that the words for "none found" fit. */
  expects: z
    .string()
    .nullish()
    .transform((value): (typeof EXPECTS)[number] => EXPECTS.find((candidate) => candidate === value) ?? 'program'),
  /** The file names the engine's program has on this PC; the first is the one to look for. */
  expected: list(z.string()),
  /** The programs found, the nearest to the folder first. */
  candidates: list(RuntimeCandidateSchema),
  /** More programs were found than `candidates` holds. */
  more: flag,
  /** The search ran out of listings before it reached the end of the folder: it may have missed programs. */
  cut: flag,
  /** A file with the program's name is there and was left out: it cannot be run from here, it is a link out of the folder, or it is not in an environment of its own. */
  blocked: flag,
  /** The picked file is not in an environment of its own, so it was left out (a file pick only). */
  outside_environment: flag,
  /** Why no program was run to read a version: `model` while one serves, `waiting` while the background service is not settled; `null` when the probe ran. */
  version_held: maybe(z.enum(['model', 'waiting'])),
});

export type RuntimeCandidate = z.output<typeof RuntimeCandidateSchema>;
export type LocatedRuntime = z.output<typeof LocatedRuntimeSchema>;

/**
 * The locate method of `IbApi`. `path` is a folder (searched) or a program file (taken as it is);
 * the answer says which it was. A path that cannot be looked at (gone, not readable) is a rejected
 * call with the library's words.
 */
export interface LocateApi {
  runtime(backend: string, path: string): Promise<LocatedRuntime>;
}
