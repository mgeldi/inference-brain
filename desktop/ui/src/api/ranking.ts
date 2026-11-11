// The recommendation of an engine, as the product service writes it (`engine_ranking` of the
// product snapshot; `src/product/engine_recommendation`): every engine the product has an adapter
// for, in order of recommendation, with the codes behind its place and the way it gets onto the PC.
// The library does the ranking; this file only reads the codes, and the wizard words them.
//
// The reader is tolerant like `schemas.ts`: an absent ranking reads as an empty one (a producer
// that does not say), a key that is missing reads as its default, and a word this build does not
// know reads as `unknown`. `wire/ranking.json` is what the Rust types write, and
// `__tests__/rankingWire.test.ts` reads it with the schema below.
import { z } from 'zod';

import { flag, list, maybe, text, tolerantList, word } from './tolerant';

// --- words ---------------------------------------------------------------------------------------

/** What the order rests on (`RankingBasis`). */
export const RANKING_BASES = ['declared', 'measured', 'unreadable'] as const;
/** The graphics card makers an engine can use (`GpuVendor`). */
export const GPU_VENDORS = ['nvidia', 'amd', 'intel', 'apple'] as const;
/** The reasons that name what an engine is built for (`Reason`): the strengths of the "Why" line. */
export const STRENGTH_CODES = ['reads_most_models', 'moe_offload', 'single_card', 'many_requests', 'frugal'] as const;
/** The reasons that are caveats (`Reason`): the "Note" line, never a reason to choose an engine. */
export const CAUTION_CODES = ['moe_needs_memory', 'moe_memory_unknown', 'runs_on_processor', 'no_gpu_found', 'prepared_models', 'own_model_format'] as const;
/** Every code that carries no figure. */
export const FACT_CODES = [...STRENGTH_CODES, ...CAUTION_CODES] as const;
/** The reasons that carry a measured figure (`Reason`). */
export const MEASURED_CODES = ['measured_fastest', 'measured_slower'] as const;
const REASON_CODES = [...MEASURED_CODES, ...FACT_CODES] as const;

export type GpuVendorId = (typeof GPU_VENDORS)[number] | 'unknown';
export type ReasonCode = (typeof REASON_CODES)[number] | 'unknown';

// --- the route ------------------------------------------------------------------------------------

/** How an engine gets onto the PC (`InstallRoute`). */
export type Route =
  /** The product downloads and installs the tested version. */
  | { readonly kind: 'automatic' }
  /** The person has the engine; the product registers it where it stands. */
  | { readonly kind: 'adopt' }
  /** A manual setup the Engines screen walks through, in `layer` (`WSL2`). */
  | { readonly kind: 'guided'; readonly layer: string }
  /** The product has no way to run it on this system. */
  | { readonly kind: 'unavailable'; readonly because: 'platform' }
  /** It needs a card of one of `vendors` (any card when empty), and this PC has none. */
  | { readonly kind: 'unavailable'; readonly because: 'needs_gpu'; readonly vendors: readonly GpuVendorId[] }
  /** A word this build does not know. */
  | { readonly kind: 'unknown' };

export const RouteSchema = z
  .object({
    kind: word(['automatic', 'adopt', 'guided', 'unavailable']),
    layer: text,
    because: word(['platform', 'needs_gpu']),
    vendors: list(word(GPU_VENDORS)),
  })
  .nullish()
  .transform((value): Route => {
    switch (value?.kind) {
      case 'automatic':
      case 'adopt':
        return { kind: value.kind };
      case 'guided':
        return { kind: 'guided', layer: value.layer };
      case 'unavailable':
        return value.because === 'needs_gpu'
          ? { kind: 'unavailable', because: 'needs_gpu', vendors: value.vendors }
          : { kind: 'unavailable', because: 'platform' };
      default:
        return { kind: 'unknown' };
    }
  });

// --- the reasons ------------------------------------------------------------------------------------

/** One reason behind an engine's place (`Reason`): a code, and for a measurement its figure and build. */
export interface Reason {
  readonly code: ReasonCode;
  /** The engine build a measurement was taken on; empty for a declared reason. */
  readonly build: string;
  readonly tokensPerSecond: number | null;
  /** The engine that was faster on the same model, for `measured_slower`: a backend kind. */
  readonly fastest: string;
  /** The figure is not for the build the person gets (the registered or installed one). */
  readonly buildDiffers: boolean;
}

const ReasonSchema = z
  .object({
    code: word(REASON_CODES),
    build: text,
    tokens_per_second: maybe(z.number()),
    fastest: text,
    build_differs: flag,
  })
  .transform(
    (value): Reason => ({
      code: value.code,
      build: value.build,
      tokensPerSecond: value.tokens_per_second,
      fastest: value.fastest,
      buildDiffers: value.build_differs,
    }),
  );

// --- the ranking ------------------------------------------------------------------------------------

/**
 * One engine's place (`EngineRank`): its `backend` kind (`llama-cpp`, `strata`, …), its `place` from
 * 1 (the engines that can be used come first), whether it is the `recommended` one (the first engine
 * that can be used; at most one engine is), the `route` onto the PC, the `reasons` for the place
 * (a measurement, what the engine is built for) and the `cautions` (what to know before choosing it).
 * An entry without a backend does not read.
 */
const EngineRankSchema = z
  .object({
    backend: text,
    place: z
      .number()
      .nullish()
      .transform((value) => value ?? 0),
    recommended: flag,
    route: RouteSchema,
    reasons: tolerantList(ReasonSchema),
    cautions: tolerantList(ReasonSchema),
  })
  .refine((rank) => rank.backend !== '');

export type EngineRank = z.output<typeof EngineRankSchema>;

export const EngineRankingSchema = z.object({
  basis: word(RANKING_BASES),
  engines: tolerantList(EngineRankSchema),
  /** The recipe files that could not be read and were left out of the measurements, by name. */
  skipped: list(z.string()),
});

export type EngineRanking = z.output<typeof EngineRankingSchema>;

/** A producer that does not say: no engines, and the order rests on nothing it can name. */
export const NO_RANKING: EngineRanking = { basis: 'declared', engines: [], skipped: [] };

/** The key of the product snapshot: absent reads as `NO_RANKING`. */
export const SnapshotRankingSchema = EngineRankingSchema.nullish().transform((value): EngineRanking => value ?? NO_RANKING);
