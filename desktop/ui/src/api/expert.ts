// What the Expert view of a model page reads beyond the profile preview of the Simple view:
//
//  - the preview of raw arguments that are typed but not saved: the shell's `profile_preview` takes
//    the tokens of the text being typed (`args`) and answers the same document over them, so the
//    effective command, the conflicts and the arguments no typed field holds follow what is typed;
//  - the facts behind the options of the typed profile (`profile_facts`): every choice of a setting
//    with a closed set of words (the cache types, the speculative methods) available or locked with a
//    stable word for why, the layers of the model, whether the file carries an MTP head, whether its
//    chat template asks the model to think, the projector file, the named sampling sets of the
//    model's family, and whether a draft model is there. Each is
//    read by the library from the engine's own declaration, the files of its installation, the GGUF
//    and the catalog: nothing here is a table of the page's.
//
// The shell answers both, the fixture answers both, and a page over a daemon of an older shell has
// neither and says in words what it cannot tell. Read once, here, at the edge: the document of the
// shell is snake_case, the page's own type is camelCase, and a word the window does not know is
// "cannot tell", never a guess.
import { z } from 'zod';

import type { KnobEdit, ProfilePreview } from './preview';
import type { StagedReader } from './vision';

/** Why an option cannot be chosen, by a stable word; the page has the sentence for each. */
export type OptionLock =
  /** The active build of the engine lacks it; `build` names another build of this PC that has it, when one is known to. */
  | { readonly code: 'needs_build'; readonly build: string | null }
  /** No small model that could draft for this one is on this PC. */
  | { readonly code: 'no_draft_model' }
  /** The engine has no such choice. */
  | { readonly code: 'unsupported' }
  /** The library cannot tell: the files that decide it cannot be compared or read. */
  | { readonly code: 'unknown' };

export interface KvTypeFact {
  /** The type as the engine spells it (`q8_0`). */
  readonly value: string;
  /** Why it cannot be chosen, or `null` when it can. */
  readonly lock: OptionLock | null;
}

/** One choice of one setting of the typed profile. */
export interface OptionFact {
  /** The setting as the profile names it (`kv.k`, `speculative.mode`). */
  readonly field: string;
  /** The choice, in the profile's word (`q8_0`, `mtp`). */
  readonly value: string;
  readonly lock: OptionLock | null;
}

export interface SamplingSetFact {
  /** The name the catalog stores (`qwen-thinking`). */
  readonly id: string;
  /** What the set stands for. */
  readonly label: string;
  /** The values it states, as the sampling fields spell them (`temperature`, `top_p`, ...). */
  readonly values: readonly { readonly name: string; readonly value: string }[];
}

export interface ProjectorFact {
  /** The file name of the projector. */
  readonly file: string;
  readonly sizeMib: number | null;
}

export interface ProfileFacts {
  /** Layers of the model, for "N of N" beside the layer count; `null` when the file was not read. */
  readonly layers: number | null;
  /** The cache types of the engine, each available or locked. Empty: the page offers the common ones and no more. */
  readonly kvTypes: readonly KvTypeFact[];
  /** Every choice of every closed setting, locked or not (the cache types are among them). */
  readonly options: readonly OptionFact[];
  /** Why draft-model decoding cannot be chosen; `null` when it can. */
  readonly draftModel: OptionLock | null;
  /** Whether the weights carry an MTP head; `null` when not read. */
  readonly mtpHead: boolean | null;
  /** Whether the start loads draft layers of their own (Strata's complete `--mtp` folder). */
  readonly draftLayers: boolean;
  /** Whether the file's chat template asks the model to think; `null` when no template could be read. */
  readonly thinks: boolean | null;
  readonly samplingSets: readonly SamplingSetFact[];
  readonly projector: ProjectorFact | null;
}

export interface ExpertApi {
  /**
   * The preview of `modelKey` with `edits` staged and its raw arguments replaced by `args` (the
   * tokens of the text being typed), and the picture reader staged beside them. `unset` names
   * profile fields that leave the row first (as `IbApi.preview`). Nothing is saved.
   */
  previewArgs(modelKey: string, edits: readonly KnobEdit[], args: readonly string[], reader?: StagedReader, unset?: readonly string[]): Promise<ProfilePreview>;
  facts(modelKey: string): Promise<ProfileFacts>;
}

// --- the document of the shell ---------------------------------------------------------------------

const LOCK_CODES = ['needs_build', 'no_draft_model', 'unsupported', 'unknown'] as const;

/** A lock out of the document: a code this window does not know is "cannot tell", never "available". */
function readLock(value: unknown): OptionLock | null {
  if (value === null || value === undefined) return null;
  const parsed = z.object({ code: z.string(), build: z.string().nullish() }).safeParse(value);
  if (!parsed.success) return { code: 'unknown' };
  switch (LOCK_CODES.find((code) => code === parsed.data.code)) {
    case 'needs_build':
      return { code: 'needs_build', build: parsed.data.build ?? null };
    case 'no_draft_model':
      return { code: 'no_draft_model' };
    case 'unsupported':
      return { code: 'unsupported' };
    case 'unknown':
    case undefined:
      return { code: 'unknown' };
  }
}

const maybe = <T extends z.ZodType>(schema: T) => schema.nullish().transform((value) => value ?? null);
const list = <T extends z.ZodType>(item: T) =>
  z
    .array(item)
    .nullish()
    .transform((value) => value ?? []);
const text = z
  .string()
  .nullish()
  .transform((value) => value ?? '');

const OptionSchema = z.object({
  field: text,
  value: text,
  // The lock is kept as the unread value and read by `readLock` below, so that a code from a newer shell is one word.
  lock: z.unknown().transform((value) => readLock(value)),
});

const SamplingSetSchema = z.object({
  id: text,
  label: text,
  values: list(z.object({ name: text, value: text })),
});

/**
 * The cache types the options list: those of `kv.k` (the cache of an engine with a K and a V side states
 * the same set for both), else those of `kv`, each once.
 */
function kvTypesOf(options: readonly OptionFact[]): readonly KvTypeFact[] {
  const field = options.some((option) => option.field === 'kv.k') ? 'kv.k' : 'kv';
  const seen = new Set<string>();
  return options.flatMap((option) => {
    if (option.field !== field || seen.has(option.value)) return [];
    seen.add(option.value);
    return [{ value: option.value, lock: option.lock }];
  });
}

/** The answer of `profile_facts`, a mirror of `ProfileFacts` in `src/desktop/facts.rs`. */
export const ProfileFactsSchema = z
  .object({
    layers: maybe(z.number()),
    options: list(OptionSchema),
    draft_model: z.unknown().transform((value) => readLock(value)),
    mtp_head: maybe(z.boolean()),
    draft_layers: z.boolean().optional().default(false),
    thinks: maybe(z.boolean()),
    sampling_sets: list(SamplingSetSchema),
    projector: maybe(z.object({ file: text, size_mib: maybe(z.number()) })),
  })
  .transform(
    (wire): ProfileFacts => ({
      layers: wire.layers,
      kvTypes: kvTypesOf(wire.options),
      options: wire.options,
      draftModel: wire.draft_model,
      mtpHead: wire.mtp_head,
      draftLayers: wire.draft_layers,
      thinks: wire.thinks,
      samplingSets: wire.sampling_sets,
      projector: wire.projector === null ? null : { file: wire.projector.file, sizeMib: wire.projector.size_mib },
    }),
  );

/**
 * Whether a lock closes its choice. A lock that is a verdict (the build lacks it, the engine has no such
 * choice, no model can draft) does. "Cannot tell" does not: the person can still choose it, and the
 * page says only that the library cannot tell, so a choice that is fine is never blocked on a guess.
 */
export function closesChoice(lock: OptionLock | null): boolean {
  return lock !== null && lock.code !== 'unknown';
}

/** The lock the profile states on the choice `value` of `field`, `null` when it is available or the facts do not list it. */
export function lockOf(facts: ProfileFacts | null, field: string, value: string): OptionLock | null {
  return facts?.options.find((option) => option.field === field && option.value === value)?.lock ?? null;
}
