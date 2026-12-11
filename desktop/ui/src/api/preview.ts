// The profile preview: the wire document of the shell's `profile_preview` command, and the words
// the screens draw from it. One file owns the preview's contract, so a lane that adds a command
// adds a file (the plan's `desktop/ui/src/api/<area>.ts`).
//
// Behind the command sits `inference_brain::desktop::preview`: the library owns `LaunchPlan`, the
// engine's knob tables and the VRAM estimate, and answers with the estimate in its parts, the state
// of every knob (editable, locked with the lift's reason, or held by a raw argument), the effective
// command with the overridden flags struck, the precedence ladder, the warnings of the rules that
// read the model file, the one-time argv diff of a first lift and the identity change. The window
// draws what it answers, and saves nothing: a preview touches no catalog file, no daemon and no
// process.
//
// The same document is what a scenario file carries for the fixture build, and the fixture's own
// answer of an edited row is `fixturePreview.ts`. The fixture formula (there, documented) is the
// estimate: the weights on disk, the fixed engine allowance, the KV cache at 16 KiB a token (the
// calibration of one measured model at f16; a real row's cache is sized from its model file's own
// dimensions and the cache types its launch states, and is `null` when the library cannot size it
// — a type the engine's table does not name, never f16), and the vision projector the card holds,
// judged against the scenario's synthetic card. A fixture row has no model file, states no cache
// types and no projector, so its figures are the plain ones; a real row's come from the library.
import { z } from 'zod';
import { MIB_PER_GIB } from '../lib/size';
import { FitSchema } from './fit';

// --- the document -------------------------------------------------------------------------------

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

/** A `Vec<T>`: absent and `null` read as the empty list. */
function list<T extends z.ZodType>(item: T) {
  return z
    .array(item)
    .nullish()
    .transform((value) => value ?? []);
}

/** A closed set of words, read the way the wire's enums are: any other word is `unknown`. */
function word<const W extends readonly [string, ...string[]]>(words: W) {
  return z
    .string()
    .nullish()
    .transform((value): W[number] | 'unknown' => words.find((candidate) => candidate === value) ?? 'unknown');
}

/** Who stated a knob's value, lowest rank first: `Source` of the library. */
export const KNOB_SOURCES = ['raw', 'row', 'preset', 'request', 'default'] as const;

/** The verdict words of the rail. `nofit` is the mockup's word, not `no_fit`. */
export const VERDICT_STATES = ['fits', 'tight', 'nofit', 'unknown'] as const;

/** The link a locked knob names: the Expert screen's raw-arguments field. */
export const KNOB_LINKS = ['raw-args'] as const;

const SourceSchema = word(KNOB_SOURCES);

const VerdictSchema = z.discriminatedUnion('state', [
  z.object({ state: z.literal('fits'), free_mib: count }),
  z.object({ state: z.literal('tight'), free_mib: count }),
  z.object({ state: z.literal('nofit'), shortfall_mib: count }),
  z.object({ state: z.literal('unknown') }),
]);

// The gate of one knob. A locked gate carries the refusal twice: `reason` is the library's own
// sentence, and `code` is the stable word for its kind, with `field` and `option` the names its
// words fill (`lift::LiftError::refusal` of the library). The window maps the code, so a German page
// answers in German; a code this build has no words for shows the sentence behind a lead. An older
// shell's gate has no code, which reads as the empty word and takes the lead.
const GateSchema = z.discriminatedUnion('state', [
  z.object({ state: z.literal('editable') }),
  z.object({
    state: z.literal('locked'),
    reason: text,
    code: text.optional(),
    field: z.string().nullish(),
    option: z.string().nullish(),
    link: text,
  }),
  z.object({ state: z.literal('set_by_raw'), arg: text }),
]);

// The estimate in the parts a rail draws. `kv_mib` is the cache of the context **sized from the
// model file's own dimensions at the types the launch caches at** (a q8_0 cache is about half of
// an f16 one), or the calibrated 16 KiB a token for a file that states too little; `null` when
// the cache cannot be sized (a cache type the engine's table does not name, a TurboQuant cache
// over a file that was not read). `projector_mib` is the vision projector the card holds: 0 for a
// launch that names none or keeps it in system memory, and `null` when the launch loads one whose
// file is not there. An unknown part leaves `total_mib` `null` too.
const EstimateSchema = z.object({
  weights_mib: maybe(count),
  kv_mib: maybe(count),
  projector_mib: maybe(count),
  engine_mib: count,
  other_mib: count,
  total_mib: maybe(count),
});

// The most context the row's model can serve, from the metadata of its own file: where a ladder
// of sizes stops. `null` is a model file that said nothing, which is an unknown and not a small
// ceiling; a window then keeps the ladder it shows with no figure to go by.
const MaxContextSchema = z.object({
  tokens: count,
  widened_by_rope_scaling: z.boolean().nullish().transform((v) => v ?? false),
});

/** How the launch's own rope words stand to the product: none of them, exactly what the slider writes, or anything else. */
export const REACH_ROWS = ['none', 'managed', 'custom'] as const;

/** Who says an extension works: the model's makers, the engine's makers, a run recorded in this repository. */
export const REACH_BASES = ['maker', 'engine', 'measured'] as const;

/** The one method the window writes for `rope.scaling`. */
export const REACH_METHODS = ['yarn'] as const;

// One stop past the trained length: the memory it is, and the text the window writes for `rope.scale`.
const ReachStopSchema = z.object({ tokens: count, scale: text });

// What the Memory slider may write for this model on this engine, past the length the model was
// trained for (`pairs/context.toml`, matched by the library). `method` and `basis` are closed sets:
// a word this build does not know is `unknown`, and the window then treats the extension as absent
// (it cannot say who vouches for it). `companions` are typed edits to send with an extended size.
const ReachExtensionSchema = z.object({
  method: word(REACH_METHODS),
  original_context: count,
  max_tokens: count,
  stops: list(ReachStopSchema),
  basis: word(REACH_BASES),
  // Whether the source states the factor of its recipe: `false` where it says only how far the memory
  // reaches and the factor of each stop is worked out by the library (the page then says so).
  scale_stated: z.boolean(),
  source: text,
  companions: list(z.object({ field: text, value: text })),
});

// How long the model's memory can be and why (`context_reach`): the length its file states (a stop
// above it is the extended zone), how the row's own rope words stand to the product, the family of
// the table it matched (`null`: none; `extends`: the table documents a longer reach for it on some
// engine, so an absent extension is this engine's limit and not the model's), and the extension the
// slider may write (`null`: none).
// Absent when the model file states no length: the window then behaves as it did without it.
const ContextReachSchema = z.object({
  trained_tokens: count,
  row: word(REACH_ROWS),
  family: maybe(z.object({ id: text, label: text, extends: z.boolean() })),
  extension: maybe(ReachExtensionSchema),
});

const GpuSchema = z.object({
  total_mib: maybe(count),
  free_mib: maybe(count),
  held_by_model_mib: maybe(count),
});

// The host's memory: in all, available now, and the reserve every judgement of system memory keeps
// free of any model (the library's one rule, `launcher::fit::ram_margin`): the page compares what the
// programs running now leave after a launch with it and holds no number of its own.
const RamSchema = z.object({ total_mib: maybe(count), free_mib: maybe(count), reserve_mib: maybe(count) });

const KnobSchema = z.object({
  name: text,
  knob: text,
  fields: list(text),
  value: maybe(text),
  source: maybe(SourceSchema),
  takes: text,
  gate: GateSchema,
  /**
   * The figure is bounded by the memory of the row and the row states one above it: the launch
   * carries the bound (`value`), so the figure follows the memory. Absent when it does not.
   */
  follows_memory: z.boolean().optional(),
});

const ArgSchema = z.object({ text, source: SourceSchema, struck: z.boolean().nullish().transform((v) => v ?? false), added: z.boolean().nullish().transform((v) => v ?? false) });

const LadderSchema = z.object({
  knob: text,
  field: text,
  value: text,
  source: SourceSchema,
  counts: z.boolean().nullish().transform((v) => v ?? false),
  note: maybe(text),
});

const WarningSchema = z.object({ rule: text, detail: text, why: text });
const DiffSchema = z.object({ from: list(text), to: list(text), lifted: list(text) });
const IdSchema = z.object({ from: text, to: text, changed: z.boolean().nullish().transform((v) => v ?? false) });
const IdsSchema = z.object({ profile_id: IdSchema, cache_id: IdSchema });

/** The answer of `profile_preview`, a mirror of `ProfilePreview` in `src/desktop/preview.rs`. */
export const ProfilePreviewSchema = z.object({
  model: text,
  /**
   * The revision of the catalog text the preview was made from. `apply_profile_edits` carries it
   * back as `catalog_revision`, and the core refuses the apply when the file has moved on. Absent
   * from an older core's answer.
   */
  catalog_revision: z.string().optional(),
  engine: text,
  /** The total the launch preview will write for a row with a legacy context key. */
  catalog_context: z.number().int().positive().optional(),
  estimate: EstimateSchema.nullish().transform((value) => value ?? {
    weights_mib: null,
    kv_mib: null,
    projector_mib: null,
    engine_mib: 0,
    other_mib: 0,
    total_mib: null,
  }),
  max_context: maybe(MaxContextSchema),
  /** The launch's declared slot limit, when known. */
  max_slots: z.number().int().positive().optional(),
  /**
   * How far the model's memory is known to reach, and the extension the slider may write past the
   * length the file states (`pairs/context.toml`). Absent from an older core's answer and for a file
   * that states no length.
   */
  context_reach: maybe(ContextReachSchema),
  gpu: GpuSchema.nullish().transform((value) => value ?? { total_mib: null, free_mib: null, held_by_model_mib: null }),
  ram: RamSchema.nullish().transform((value) => value ?? { total_mib: null, free_mib: null, reserve_mib: null }),
  verdict: VerdictSchema,
  knobs: list(KnobSchema),
  effective_args: list(ArgSchema),
  precedence: list(LadderSchema),
  warnings: list(WarningSchema),
  lift_required: maybe(DiffSchema),
  identity_change: maybe(IdsSchema),
  /**
   * The raw arguments no typed field holds: each option the row's `args` state that the engine has no
   * knob for, with its values, as written. They go to the engine as written and the typed profile can
   * neither show nor change them. Absent from an older core's answer.
   */
  untyped_args: list(text),
  /**
   * The daemon's fit of this launch (`preview_fit`): the parts its engine's rule places and the
   * verdict, what a launch the estimate says nothing about (experts in system memory) is judged by.
   * Absent from an older core's answer and where the rule has nothing to place.
   */
  fit: maybe(FitSchema),
});

/** One staged knob edit, as the window sends it: the field as the catalog names it, and the word. */
export const KnobEditSchema = z.object({ field: text, value: text });

export type KnobSource = z.output<typeof SourceSchema>;
export type Verdict = z.output<typeof VerdictSchema>;
export type KnobGate = z.output<typeof GateSchema>;
export type Estimate = z.output<typeof EstimateSchema>;
export type GpuFacts = z.output<typeof GpuSchema>;
export type RamFacts = z.output<typeof RamSchema>;
export type KnobState = z.output<typeof KnobSchema>;
export type ArgSpan = z.output<typeof ArgSchema>;
export type PrecedenceRow = z.output<typeof LadderSchema>;
export type PlanWarning = z.output<typeof WarningSchema>;
export type ArgvDiff = z.output<typeof DiffSchema>;
export type IdentityChange = z.output<typeof IdsSchema>;
export type ProfilePreview = z.output<typeof ProfilePreviewSchema>;
export type KnobEdit = z.output<typeof KnobEditSchema>;
export type ContextReach = z.output<typeof ContextReachSchema>;
export type ReachExtension = z.output<typeof ReachExtensionSchema>;
export type ReachRow = z.output<typeof ContextReachSchema>['row'];
export type ReachBasis = Exclude<z.output<typeof ReachExtensionSchema>['basis'], 'unknown'>;
export type ReachStop = z.output<typeof ReachStopSchema>;

/**
 * The edits of a preview request. The shell reads the plain list, or the object form that also names
 * profile fields that leave the row (`unset`: the typed key goes, a table left empty goes with it,
 * and every raw occurrence of the field's options leaves `args`). The object form is sent only when
 * something leaves, so a shell that does not know it never meets it.
 */
export function editsPayload(edits: readonly KnobEdit[], unset: readonly string[] = []): readonly KnobEdit[] | { readonly set: readonly KnobEdit[]; readonly unset: readonly string[] } {
  return unset.length === 0 ? edits : { set: edits, unset };
}

// The command and the payload names, in one place: the shell's command is `profile_preview` with
// the arguments `model_key` and `edits`, camelCased at the boundary as Tauri does.
export const PREVIEW_COMMAND = 'profile_preview';

/** The fixed engine allowance the estimate carries, in MiB: what the context and buffers cost. */
export const ENGINE_ALLOWANCE_MIB = 2048;

/** Context tokens per MiB of KV cache: 16 KiB a token, the same figure the daemon's estimate uses. */
export const TOKENS_PER_KV_MIB = 64;

/** MiB as the rail words it: a gigabyte figure, one decimal. `i18n/format.ts` puts the locale and
 * the unit on it; this is the arithmetic, so a screen and a test read the same number. */
export function gibOf(mib: number): number {
  return mib / MIB_PER_GIB;
}
