// The recommendation of a model and an engine together, as the product service writes it (`pairs` of
// the product snapshot; `src/product/pairs`): per purpose, the best pair for this PC, up to
// three alternatives each with its role, and at most one pair that must be set up by hand. The
// library judges what fits, how fast it would answer and in which order; this file only reads the
// codes, and the wizard words them (`screens/wizard/pairWords.ts`). A code is never a sentence.
//
// The reader is tolerant like `ranking.ts`: an absent recommendation reads as an empty one (a
// producer that does not say), a key that is missing reads as its default, a word this build does
// not know reads as `unknown`, and a pair that does not read is dropped instead of failing the whole
// product snapshot. `wire/pairs.json` is what the Rust types write, and
// `__tests__/pairsWire.test.ts` reads it with the schema below.
//
// No screen imports this module over the API: the one seam is `IbApi.pairs`, which the shell answers
// with the one-button setup (phase c). The interface at the bottom is the shape of that slice, and
// `SetupProgress` is the picture of the chain's progress that its driver job carries (`setup` of a
// job of the product snapshot; `wire/setup-progress.json` is what the Rust types write for it).
import { z } from 'zod';

import { RouteSchema } from './ranking';
import { count, flag, list, maybe, text, tolerantList, word } from './tolerant';
import type { JobId } from './types';

// --- words ---------------------------------------------------------------------------------------

/** The parts of the one-button setup, in the order they run (`SetupPart`). */
export const SETUP_PARTS = ['engine', 'model', 'start'] as const;
/** Where one part stands (`PartState`). */
export const PART_STATES = ['waiting', 'running', 'done', 'skipped', 'failed', 'cancelled'] as const;
/** Why a part had nothing to do (`SkipBecause`). */
export const SKIP_BECAUSE = ['already_installed', 'already_here', 'found_in_models_folder', 'another_model_runs'] as const;
/** Why a part failed (`FailBecause`). */
export const FAIL_BECAUSE = ['install', 'download', 'add_row', 'add_found', 'old_catalog', 'other_file_there', 'prepare', 'start', 'memory_check'] as const;

/** What a model is mostly used for (`Purpose`): the two lists of the step. */
export const PURPOSES = ['general', 'coding'] as const;
/** The curator's order of answer quality within the shipped list (`QualityTier`). */
export const QUALITY_TIERS = ['basic', 'good', 'strong', 'very_strong'] as const;
/** Where a pair runs (`PlacementKind`). */
export const PLACEMENT_KINDS = ['card', 'experts_in_memory', 'processor'] as const;
/** Why a pair is on the list (`PairRole`). */
export const PAIR_ROLES = ['recommended', 'balanced', 'better_answers', 'faster', 'longer_memory', 'smaller_download', 'also_good', 'older_model', 'manual_setup'] as const;
/** Why the top pair is the top (`PairLead`). */
export const PAIR_LEADS = ['best_balance', 'best_but_slow', 'only_fit'] as const;
/** How fast an estimated pair would answer (`SpeedClass`). */
export const SPEED_CLASSES = ['fast', 'smooth', 'slow'] as const;
/** Why a pair is set up by hand (`ManualBecause`). */
export const MANUAL_BECAUSE = ['needs_prepared_model', 'engine_guided', 'engine_adopt'] as const;
/** The memory a pair did not fit in (`Pool`). */
export const POOLS = ['card', 'system'] as const;
/** Why the list was judged on the processor (`ProcessorBecause`). */
export const PROCESSOR_BECAUSE = ['no_card', 'card_memory_unknown'] as const;
/** What the speeds of the list rest on (`PairBasis`). */
export const PAIR_BASES = ['estimated', 'measured'] as const;
/** What one pair's recommendation rests on (`PickBasis`): a measurement on this very PC, the maintainer's statement, or an estimate. */
export const PICK_BASES = ['measured', 'curated', 'estimated'] as const;

export type PurposeId = (typeof PURPOSES)[number];
export type SetupPartId = (typeof SETUP_PARTS)[number];
export type SkipId = (typeof SKIP_BECAUSE)[number] | 'unknown';
export type FailId = (typeof FAIL_BECAUSE)[number] | 'unknown';
export type QualityId = (typeof QUALITY_TIERS)[number] | 'unknown';
export type PlacementId = (typeof PLACEMENT_KINDS)[number] | 'unknown';
export type RoleId = (typeof PAIR_ROLES)[number] | 'unknown';
export type LeadId = (typeof PAIR_LEADS)[number] | 'unknown';
export type SpeedClassId = (typeof SPEED_CLASSES)[number] | 'unknown';
export type ManualBecauseId = (typeof MANUAL_BECAUSE)[number] | 'unknown';
export type PickBasisId = (typeof PICK_BASES)[number] | 'unknown';
export type PoolId = (typeof POOLS)[number] | 'unknown';
export type ProcessorBecauseId = (typeof PROCESSOR_BECAUSE)[number] | 'unknown';

/** The line rate a download time is worked out at when a producer does not say (`reference_mbit`). */
export const DEFAULT_REFERENCE_MBIT = 100;

/** An `Option<T>` whose value is read leniently: one that does not read is `null`, not an error. */
function tolerantMaybe<T extends z.ZodType>(item: T) {
  return z
    .unknown()
    .optional()
    .transform((value): z.output<T> | null => {
      const read = item.safeParse(value);
      return value === undefined || value === null || !read.success ? null : read.data;
    });
}

// --- the parts of a pair ---------------------------------------------------------------------------

/** `Placement`: where the pair runs, with how much memory, and the context the judge had to lower. */
const PlacementSchema = z.object({
  kind: word(PLACEMENT_KINDS),
  context: count,
  /** The candidate's own context when the judge had to lower it; `null` when it did not. */
  lowered_from: maybe(z.number()),
  /** What stands on the graphics card, in MiB. */
  card_mib: maybe(z.number()),
  /** What stands in system memory, in MiB. */
  ram_mib: maybe(z.number()),
  /** The layers the engine is told to put on the card: `0` for the processor, absent for the others. The shell writes it into the row; the window only carries it. */
  gpu_layers: maybe(z.number()),
  /** The pair runs in its low-RAM mode here: part of the model is read from the SSD while it answers. Absent is `false`. */
  low_ram: z.boolean().optional(),
});

/** `Placement`: where a pair runs. */
export type Placement = z.output<typeof PlacementSchema>;

/**
 * `PairSpeed`: a figure measured on a PC of this class (with the build it was measured on and the
 * machine in numbers), or a class that was estimated. A word of another shape reads as `unknown`;
 * the window then says no speed rather than making one up.
 */
export type PairSpeed =
  | {
      readonly kind: 'measured';
      readonly tokens_per_second: number;
      readonly build: string;
      readonly flavour?: string;
      /** The figure is not for the build the person gets. */
      readonly build_differs: boolean;
      readonly measured_on: string;
      readonly vram_mib: number | null;
      readonly gpu_count: number | null;
      readonly ram_mib: number | null;
    }
  | { readonly kind: 'estimated'; readonly class: SpeedClassId }
  | { readonly kind: 'unknown' };

const SpeedSchema = z
  .object({
    kind: word(['measured', 'estimated']),
    tokens_per_second: maybe(z.number()),
    build: text,
    flavour: text,
    build_differs: flag,
    measured_on: text,
    vram_mib: maybe(z.number()),
    gpu_count: maybe(z.number()),
    ram_mib: maybe(z.number()),
    class: word(SPEED_CLASSES),
  })
  .transform((value): PairSpeed => {
    if (value.kind === 'estimated') return { kind: 'estimated', class: value.class };
    if (value.kind !== 'measured' || value.tokens_per_second === null) return { kind: 'unknown' };
    return {
      kind: 'measured',
      tokens_per_second: value.tokens_per_second,
      build: value.build,
      ...(value.flavour === '' ? {} : { flavour: value.flavour }),
      build_differs: value.build_differs,
      measured_on: value.measured_on,
      vram_mib: value.vram_mib,
      gpu_count: value.gpu_count,
      ram_mib: value.ram_mib,
    };
  });

/** `SetupRoute`: whether one button does it all, or the pair is set up by hand and why. */
export type SetupRoute =
  | { readonly kind: 'one_button' }
  | { readonly kind: 'manual'; readonly because: ManualBecauseId }
  | { readonly kind: 'unknown' };

const SetupRouteSchema = z
  .object({ kind: word(['one_button', 'manual']), because: word(MANUAL_BECAUSE) })
  .nullish()
  .transform((value): SetupRoute => {
    switch (value?.kind) {
      case 'one_button':
        return { kind: 'one_button' };
      case 'manual':
        return { kind: 'manual', because: value.because };
      default:
        return { kind: 'unknown' };
    }
  });

/** `PairCaution`: what this PC's state speaks against a pair. A kind this build does not know is left out. */
const PairCautionSchema = z.discriminatedUnion('kind', [z.object({ kind: z.literal('commit_tight'), needs_mib: z.number(), free_mib: z.number() })]);

export type PairCaution = z.output<typeof PairCautionSchema>;

/**
 * `VisionCost` of `PairVision`: why the setup leaves images off for a pair, with the figures that say
 * it. `lowers_memory`: with the picture reader the same placement holds only the lower memory (`to`,
 * in tokens, against `from` without it). `no_room`: it does not fit beside the model on this PC.
 * `disk_short`: the fit is the same, but the disk has no room for the reader.
 */
const VisionCostSchema = z.discriminatedUnion('kind', [
  z.object({ kind: z.literal('lowers_memory'), from: z.number(), to: z.number() }),
  z.object({ kind: z.literal('no_room') }),
  z.object({ kind: z.literal('disk_short') }),
]);

/**
 * `PairVision`: a pair whose model reads images. `bytes` is the picture reader's file, `on` whether the
 * setup turns images on by itself for this PC (its bytes are then in `download_bytes`, unless the file
 * is already `here`), and `cost` why not when it does not.
 */
const PairVisionSchema = z.object({
  bytes: count,
  on: flag,
  here: flag,
  cost: tolerantMaybe(VisionCostSchema),
});

export type PairVision = z.output<typeof PairVisionSchema>;

// --- a pair ----------------------------------------------------------------------------------------

/**
 * `Pair`: one model on one engine, as judged for this PC. A manual pair has no `placement` and no
 * `speed` (it is listed, not judged). `size_bytes` is what the hub says the file weighs, and
 * `download_bytes` what is left to download (zero when the model is `already_here`, the catalog key
 * of an available row of that file); `download_seconds` is that at `reference_mbit` megabits a
 * second. A pair without an `id` does not read.
 */
const PairSchema = z
  .object({
    id: text,
    label: text,
    summary: text,
    summary_de: text,
    role: word(PAIR_ROLES),
    /** The backend kind of the engine (`llama-cpp`). */
    backend: text,
    /** The registered version, when the engine is installed in a catalog that is there. */
    engine_installed: maybe(z.string()),
    /** The engine ranking's route for the backend. */
    engine_route: RouteSchema,
    repo: text,
    file: text,
    quant: text,
    licence: text,
    size_bytes: maybe(z.number()),
    already_here: maybe(z.string()),
    /** The model is here and usable, and its setup would still add what the row lacks (Swift's draft layers): the row, the bytes, and whether the candidate has draft layers at all. */
    upgrade: tolerantMaybe(z.object({ key: z.string(), download_bytes: count, draft_layers: z.boolean().optional().default(false) })),
    quality: word(QUALITY_TIERS),
    purposes: list(word(PURPOSES)),
    placement: tolerantMaybe(PlacementSchema),
    speed: tolerantMaybe(SpeedSchema),
    download_bytes: count,
    /** Of `download_bytes`, what the preparation fetches beside the model's files (the draft layers, MTP). */
    prepare_bytes: count,
    /** Of the model's files, the bytes already on this PC (whole in the models folder, or the part an interrupted setup left in staging); left out of `download_bytes`. */
    found_bytes: count,
    download_seconds: count,
    reference_mbit: count.transform((value) => (value > 0 ? value : DEFAULT_REFERENCE_MBIT)),
    setup: SetupRouteSchema,
    lead: maybe(word(PAIR_LEADS)),
    /** The smallest card (MiB) the pair fits at its smallest memory, and the system memory (MiB) it needs on the processor. */
    needs_card_mib: maybe(z.number()),
    needs_ram_mib: maybe(z.number()),
    /** Absent reads as none; a caution of a kind this build does not know is dropped. */
    cautions: tolerantList(PairCautionSchema),
    /** What the recommendation of this pair rests on; absent or unknown reads as an estimate in the words. */
    basis: word(PICK_BASES),
    /** The picture reader of a pair whose model reads images; absent when it reads none or the pair is not judged. */
    vision: tolerantMaybe(PairVisionSchema),
  })
  .refine((pair) => pair.id !== '');

export type Pair = z.output<typeof PairSchema>;

// --- a list per purpose --------------------------------------------------------------------------------

/** Pairs set aside, by the reason (`LeftOut`). */
const LeftOutSchema = z.object({ too_big: count, too_slow: count, disk_short: count, engine_unavailable: count });

export type LeftOut = z.output<typeof LeftOutSchema>;

/** Why no pair fits (`NothingFits`), with the figures that say it. */
export type NothingFits =
  | { readonly because: 'memory_unread' }
  | { readonly because: 'no_candidates' }
  | { readonly because: 'too_small'; readonly label: string; readonly pool: PoolId; readonly needs_mib: number; readonly have_mib: number }
  | { readonly because: 'disk_short'; readonly label: string; readonly needed_bytes: number; readonly free_bytes: number }
  | { readonly because: 'unknown' };

const NothingSchema = z
  .object({
    because: word(['memory_unread', 'no_candidates', 'too_small', 'disk_short']),
    label: text,
    pool: word(POOLS),
    needs_mib: count,
    have_mib: count,
    needed_bytes: count,
    free_bytes: count,
  })
  .transform((value): NothingFits => {
    switch (value.because) {
      case 'memory_unread':
      case 'no_candidates':
        return { because: value.because };
      case 'too_small':
        return { because: 'too_small', label: value.label, pool: value.pool, needs_mib: value.needs_mib, have_mib: value.have_mib };
      case 'disk_short':
        return { because: 'disk_short', label: value.label, needed_bytes: value.needed_bytes, free_bytes: value.free_bytes };
      default:
        return { because: 'unknown' };
    }
  });

/** `EngineList`: one engine's recommended pair for this PC and its alternatives. */
const EngineListSchema = z.object({
  backend: text,
  top: PairSchema,
  alternatives: tolerantList(PairSchema),
});

/**
 * `PurposeList`: the top pair of one purpose, its alternatives (each a different model, with its
 * role), the pairs that must be set up by hand, what was left out, and, when there is no top, why.
 */
const PurposeListSchema = z.object({
  purpose: word(PURPOSES),
  top: tolerantMaybe(PairSchema),
  alternatives: tolerantList(PairSchema),
  /** The same ranking by engine, best engine first; absent from an older producer. */
  by_engine: tolerantList(EngineListSchema).optional(),
  manual: tolerantList(PairSchema),
  left_out: LeftOutSchema.nullish().transform((value) => value ?? { too_big: 0, too_slow: 0, disk_short: 0, engine_unavailable: 0 }),
  nothing: tolerantMaybe(NothingSchema),
  /**
   * The pairs `left_out.too_big` counts, one each: listed after the ones that fit where an engine is
   * chosen by hand, with what they need, never recommended. Absent from an older producer.
   */
  too_big: tolerantList(PairSchema).optional(),
});

export type PurposeList = z.output<typeof PurposeListSchema>;

// --- the machine the list was judged on ---------------------------------------------------------------

/** `JudgedOn`: the graphics card, the processor and why, or nothing the memory of which could be read. */
export type JudgedOn =
  | { readonly kind: 'card' }
  | { readonly kind: 'processor'; readonly because: ProcessorBecauseId }
  | { readonly kind: 'unknown' };

const JudgedOnSchema = z
  .object({ kind: word(['card', 'processor', 'unknown']), because: word(PROCESSOR_BECAUSE) })
  .nullish()
  .transform((value): JudgedOn => {
    switch (value?.kind) {
      case 'card':
        return { kind: 'card' };
      case 'processor':
        return { kind: 'processor', because: value.because };
      default:
        return { kind: 'unknown' };
    }
  });

/**
 * `PairMachine`: what the list was judged on. The largest card counts when there are several
 * (`cards` says how many), and `free_disk_bytes` is the space of the models folder.
 */
const PairMachineSchema = z.object({
  judged_on: JudgedOnSchema,
  card_mib: maybe(z.number()),
  cards: count,
  ram_mib: maybe(z.number()),
  free_disk_bytes: maybe(z.number()),
});

export type PairMachine = z.output<typeof PairMachineSchema>;

// --- the recommendation ------------------------------------------------------------------------------

/**
 * `PairRecommendation`: one list per purpose, the machine they were judged on, what the speeds rest
 * on (`basis`), and the candidate files that could not be read and were left out, by name.
 */
export const PairRecommendationSchema = z.object({
  basis: word(PAIR_BASES),
  machine: tolerantMaybe(PairMachineSchema),
  lists: tolerantList(PurposeListSchema),
  skipped: list(z.string()),
});

export type PairRecommendation = z.output<typeof PairRecommendationSchema>;

/** A producer that does not say: no lists, so the step has nothing to recommend. */
export const NO_PAIRS: PairRecommendation = { basis: 'estimated', machine: null, lists: [], skipped: [] };

/** The key of the product snapshot: absent reads as `NO_PAIRS`. */
export const SnapshotPairsSchema = PairRecommendationSchema.nullish().transform((value): PairRecommendation => value ?? NO_PAIRS);

// --- the progress of the one-button setup ------------------------------------------------------------

/** `PartState`: where one part of the setup stands; a word this build does not know reads as `unknown`. */
export type PartState =
  | { readonly state: 'waiting' | 'running' | 'done' | 'cancelled' | 'unknown' }
  | { readonly state: 'skipped'; readonly because: SkipId }
  | { readonly state: 'failed'; readonly because: FailId };

const PartStateSchema = z
  .object({ state: word(PART_STATES), because: text })
  .nullish()
  .transform((value): PartState => {
    switch (value?.state) {
      case 'waiting':
      case 'running':
      case 'done':
      case 'cancelled':
        return { state: value.state };
      case 'skipped':
        return { state: 'skipped', because: SKIP_BECAUSE.find((because) => because === value.because) ?? 'unknown' };
      case 'failed':
        return { state: 'failed', because: FAIL_BECAUSE.find((because) => because === value.because) ?? 'unknown' };
      default:
        return { state: 'unknown' };
    }
  });

/**
 * `SetupProgress`: how far the one-button setup has got. `now` is the part that runs, or the one the
 * chain stopped at; `model_key` and `engine_version` are what the chain found out on the way.
 */
export const SetupProgressSchema = z.object({
  pair: text,
  label: text,
  now: word(SETUP_PARTS),
  engine: PartStateSchema,
  model: PartStateSchema,
  start: PartStateSchema,
  model_key: maybe(z.string()),
  engine_version: maybe(z.string()),
  /** An optional step of the preparation failed (Strata's draft layers): its tool and its own words, raw. */
  optional_failed: maybe(z.string()),
  /** The picture reader could not be fetched (its tool's own words, raw): the model is ready without it. */
  vision_failed: maybe(z.string()),
});

export type SetupProgress = z.output<typeof SetupProgressSchema>;

/** `setup` of a job: absent, and a value that does not read, are `null`, so that one job never fails the product snapshot. */
export const JobSetupSchema = tolerantMaybe(SetupProgressSchema);

// --- the API slice phase c registers -------------------------------------------------------------------

/**
 * What the window asks the shell to set up (`PairSetupRequest`): the pair as shown (its candidate id), the
 * memory and the place. The shell finds the candidate again by its id and trusts nothing else of what the
 * window showed. The schema is what `wire/setup-progress.json` is read with, and what the tests write requests by.
 */
export const PairSetupRequestSchema = z.object({
  id: z.string(),
  context: z.number(),
  placement: z.enum(PLACEMENT_KINDS),
});

export type PairSetupRequest = z.output<typeof PairSetupRequestSchema>;

/**
 * What the window asks the shell to set up from a model folder of the hub (`FolderSetupRequest`, the
 * argument of `setup_model_folder`): the repository and `revision`, the commit its page showed
 * (`ModelFolder.revision`). The shell lists the folder again and refuses a commit that has moved.
 */
export const FolderSetupRequestSchema = z.object({
  repo: z.string(),
  revision: z.string(),
});

export type FolderSetupRequest = z.output<typeof FolderSetupRequestSchema>;

/**
 * The pair method of `IbApi`, in the shape of the registration `api.ts` adds:
 *
 * ```ts
 * readonly pairs?: PairsApi;
 * ```
 *
 * `setUp` starts the chain that installs the engine, downloads the model and starts it, and answers
 * the job that carries its progress. The shell answers it with the command `setup_pair`; a build
 * without it leaves the member out, and the step then shows its recommendation with the button off.
 */
export interface PairsApi {
  setUp(request: PairSetupRequest): Promise<JobId>;
  /**
   * The same chain for a model folder of the Hugging Face tab (`setup_model_folder`): the shell plans
   * the folder from the hub's listing, then installs the engine, downloads the folder and starts it.
   * Answers the driver job, whose `setup` is the progress the pair's setup has; the job's `result` of a
   * refusal that comes before the chain (a commit that moved, no room) carries an `error_code`.
   */
  setUpFolder(request: FolderSetupRequest): Promise<JobId>;
}
