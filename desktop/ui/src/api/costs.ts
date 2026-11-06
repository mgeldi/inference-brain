// The per-option memory prices of the model page: the wire document of the shell's `profile_costs`
// command, and the words the screens draw from it. One file owns this contract, the way
// `preview.ts` owns the preview's.
//
// Behind the command sits `inference_brain::desktop::preview_costs`: the library takes the row's key
// and a list of **candidate launches** — the knob edits of each option the page draws — and answers
// one estimate, one verdict and one weight split per candidate, from **one** read of the catalog and
// **one** read of the model file. It starts nothing, writes nothing and asks no daemon, so the
// prices of the options show with the daemon gone, exactly as the rail's figures do.
//
// The arithmetic is the daemon's, not a second opinion of it: every option carries the same
// `Estimate` and `Verdict` the rail shows for that launch (`api/preview.ts`), and the placement
// figures come from the file's own tensor table. Where the daemon cannot price an option it says
// which reason it is — `gap` — and the page shows "–" with that reason on hover, never a number of
// its own.
//
// The real shell answers this; the fixture answers it too (`fixtureCosts.ts`), and a window over a
// daemon of an older shell has neither: the page then prices nothing and says what it cannot tell.
import { z } from 'zod';

import type { KnobEdit } from './preview';

const text = z
  .string()
  .nullish()
  .transform((value) => value ?? '');

/** An `Option<u64>` of the Rust types: absent and `null` both read as `null`. */
function optional() {
  return z
    .number()
    .nullish()
    .transform((value) => value ?? null);
}

/** A `Vec<T>`: absent and `null` read as the empty list. */
function list<T extends z.ZodType>(item: T) {
  return z
    .array(item)
    .nullish()
    .transform((value) => value ?? []);
}

/** The estimate in the parts a rail draws, of one candidate launch (the same object as the preview's). */
const EstimateSchema = z.object({
  weights_mib: optional(),
  kv_mib: optional(),
  projector_mib: optional(),
  engine_mib: z.number().nullish().transform((value) => value ?? 0),
  other_mib: z.number().nullish().transform((value) => value ?? 0),
  total_mib: optional(),
});

const VerdictSchema = z.discriminatedUnion('state', [
  z.object({ state: z.literal('fits'), free_mib: z.number() }),
  z.object({ state: z.literal('tight'), free_mib: z.number() }),
  z.object({ state: z.literal('nofit'), shortfall_mib: z.number() }),
  z.object({ state: z.literal('unknown') }),
]);

/** Why an option has no price, in a stable word. `refused` carries the library's own sentence. */
export const COST_GAPS = ['refused', 'cache_unpriced', 'weights_unpriced', 'offload_rules', 'unweighed'] as const;

const GapSchema = z
  .discriminatedUnion('state', [
    z.object({ state: z.literal('refused'), words: text }),
    z.object({ state: z.literal('cache_unpriced') }),
    z.object({ state: z.literal('weights_unpriced') }),
    z.object({ state: z.literal('offload_rules') }),
    z.object({ state: z.literal('unweighed') }),
  ])
  .nullish()
  .transform((gap) => gap ?? null);

const OptionSchema = z.object({
  id: text,
  estimate: EstimateSchema,
  verdict: VerdictSchema,
  /** The device memory that launch costs: weights, cache, projector and allowance together. */
  gpu_mib: optional(),
  weights_gpu_mib: optional(),
  weights_ram_mib: optional(),
  /** The bytes of the draft (MTP) blocks that launch loads: the look-ahead's share of the file. */
  draft_mib: optional(),
  /** Whether that launch leaves weights in system memory. */
  spills: z.boolean().nullish().transform((value) => value ?? false),
  gap: GapSchema,
});

const GpuSchema = z.object({
  total_mib: optional(),
  free_mib: optional(),
  held_by_model_mib: optional(),
});

const RamSchema = z.object({ total_mib: optional(), free_mib: optional() });

const MaxContextSchema = z
  .object({
    tokens: z.number(),
    widened_by_rope_scaling: z.boolean().nullish().transform((value) => value ?? false),
  })
  .nullish()
  .transform((value) => value ?? null);

/** The answer of `profile_costs`, a mirror of `CostPreview` in `src/desktop/preview_costs.rs`. */
export const CostPreviewSchema = z.object({
  model: text,
  engine: text,
  gpu: GpuSchema.nullish().transform((value) => value ?? { total_mib: null, free_mib: null, held_by_model_mib: null }),
  ram: RamSchema.nullish().transform((value) => value ?? { total_mib: null, free_mib: null }),
  max_context: MaxContextSchema,
  options: list(OptionSchema),
});

export type CostGapState = (typeof COST_GAPS)[number];
export type CostGap = z.output<typeof GapSchema>;
export type CostEstimate = z.output<typeof EstimateSchema>;
export type CostOption = z.output<typeof OptionSchema>;
export type CostPreview = z.output<typeof CostPreviewSchema>;
/** One candidate the window sends: the id it names the answer by, and the knobs that option sets. */
export interface CostCandidate {
  readonly id: string;
  readonly edits: readonly KnobEdit[];
}

/** The shell's door: one call, one read, an answer per option. */
export interface CostsApi {
  /** The prices of `candidates` for `modelKey`, in the order they were sent. */
  costs(modelKey: string, candidates: readonly CostCandidate[]): Promise<CostPreview>;
}

export const COSTS_COMMAND = 'profile_costs';

/** The most candidates one call answers: the bound `preview_costs::MAX_COST_CANDIDATES` holds. */
export const MAX_COST_CANDIDATES = 24;
