// The facts the Engines screen needs that the product snapshot does not carry: how far each
// installed build is known (tested, untested), whether it still works and why not, the version this
// release pins for each engine, a newer upstream version that is only ever an offer, and the steps of
// a guided manual setup that can be seen from here. The product snapshot gives the registered
// runtimes and what each backend supports (including whether the engine reports request figures,
// `support[].request_telemetry`); these are the product's own readings of them
// (`src/product/engine_facts.rs`, which reads `BuildVerification` of src/backends/builds.rs and the
// pins of src/product/recipes.rs).
//
// The shell answers them with the `engine_facts` command, keeps the offers switch with
// `engine_offers_set` and checks the release feeds with `engine_release_check` (`tauriApi.ts`); the
// fixture answers them too (`fixtureEngines.ts`). The wire
// is the library's: `api/wire/engines.json` is written by the Rust types (`engine_facts::wire_tests`)
// and `__tests__/enginesWire.test.ts` reads it with the schemas below. A build the product reads
// nothing of leaves its keys out, and so does the document for a fact it does not state (`runs_on`,
// `installed_ms` and `variant` of a build): the reader is tolerant like `schemas.ts` and repeats its
// private helpers, so a missing key reads as its default and a word this build does not know reads
// as `unknown`. A window whose shell has no such command (an older one) draws the screen from the
// snapshot alone and says in words what it does not know.
//
// The last section is the engine choice of one model row (UI8): which registered runtimes can read
// its file, in the same rule the product service refuses with (`src/product/service/set_engine.rs`).
// The model page lists what it returns, and the fixture applies what it decides.
import { z } from 'zod';

import type { InstallPlan, ProductSnapshot, RuntimeRegistration } from './types';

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

function word<const W extends readonly [string, ...string[]]>(words: W) {
  return z
    .string()
    .nullish()
    .transform((value): W[number] | 'unknown' => words.find((candidate) => candidate === value) ?? 'unknown');
}

const str = z.string();
const num = z.number();

// --- words ---------------------------------------------------------------------------------------

/** How far a build is known (`BuildVerification`): tried with Inference Brain, not tried, not read yet. */
export const BUILD_VERIFICATIONS = ['tested', 'untested', 'unverified'] as const;
/** Why a build does not work, by the daemon's stable word; the screen has words of its own for each. */
export const REPAIR_CODES = ['program_missing', 'requirement_missing'] as const;

// --- the facts ---------------------------------------------------------------------------------------

const HealthSchema = z
  .object({
    state: z.enum(['ok', 'broken']).catch('ok'),
    /** A stable word (`REPAIR_CODES`); any other word is shown with the daemon's `detail`. */
    code: text,
    /** What is missing or where (`CUDA toolkit 13.0`, a path): the value of the sentence for `code`. */
    subject: text,
    /** The daemon's own sentence, English, for a code this build has no words for. */
    detail: text,
  })
  .nullish()
  .transform((value) => value ?? { state: 'ok' as const, code: '', subject: '', detail: '' });

/** The kinds of build an engine comes in (`BuildKind`), by the daemon's word. */
export const BUILD_KINDS = ['cpu', 'vulkan', 'cuda', 'rocm'] as const;
/** Why a build was chosen (`BuildWhy`), by the daemon's word; the window has the sentence for each. */
export const BUILD_WHYS = [
  'nvidia_cuda',
  'nvidia_no_cuda',
  'nvidia_old_cuda',
  'nvidia_old_driver',
  'nvidia_old_card',
  'nvidia_driver_unknown',
  'card_vulkan',
  'amd_vulkan',
  'no_card',
  'no_vulkan_library',
  'no_vulkan_driver',
  'requested',
] as const;

/** Which build a plan installs and why (`BuildChoice`). */
export const BuildChoiceSchema = z.object({ kind: word(BUILD_KINDS), why: word(BUILD_WHYS) });

/** The install plan of a version (`InstallPlan`); the source is read by `planSource`. */
export const InstallPlanSchema = z.object({
  id: str,
  backend: str,
  label: str,
  version: str,
  platform: z.enum(['linux', 'windows', 'other']).catch('other'),
  architecture: str,
  source: z.json(),
  validation_args: list(str),
  known_download_bytes: maybe(num),
  requirements: list(str),
  /** Which build it installs and why; absent for an engine that comes in one build. */
  build: maybe(BuildChoiceSchema),
  /** The build of the release it installs (`cuda-13.4`); absent for an engine with one build. */
  variant: maybe(str),
});

/** Where a build runs, or that no device check was saved (`ComputeOn`). */
export const COMPUTE_ONS = ['gpu', 'processor', 'unknown'] as const;
/** Why a build that could use the card does not (`ProcessorWhy`); the window has the sentence for each. */
export const PROCESSOR_WHYS = ['cpu_build', 'missing_cuda_libraries', 'old_cuda_libraries', 'old_cuda_libraries_other_major_fits', 'missing_vulkan_loader', 'missing_vulkan_driver', 'backend_not_loaded', 'rocm_not_loaded'] as const;

/** A build the PC can go to (`BuildSwitch`); `kept` when it is the revision the registration kept, so that going to it is the roll back. */
const BuildSwitchSchema = z.object({ kind: word(BUILD_KINDS), variant: str, kept: flag });

/** Where a llama.cpp build the product installed runs on this PC (`BuildCompute`). */
export const BuildComputeSchema = z.object({
  on: word(COMPUTE_ONS),
  /** Why the card is not used; `null` when it is, and for a PC with no card. */
  why: maybe(word(PROCESSOR_WHYS)),
  /** The build that would use the card, when this PC can run one now; `kept` when it is the revision the registration kept, so that going to it is the roll back. */
  switch: maybe(BuildSwitchSchema),
  /** A build the person may choose besides it (ROCm for an AMD card on Windows); never installed unasked. */
  optional: maybe(BuildSwitchSchema),
});

/** A version newer than anything tested: an offer, never installed by itself. */
export const NewerVersionSchema = z.object({
  version: str,
  /** The plan the daemon found for it; the screen passes it to `install_runtime` and invents none. */
  plan: InstallPlanSchema,
});

/** One registered runtime, as the daemon reads it. */
export const EngineBuildFactSchema = z.object({
  runtime_id: str,
  verification: word(BUILD_VERIFICATIONS),
  /** What the build is when it is not the main line (`KV turbo2-4`). */
  variant: maybe(str),
  /** The version this release pins for the line this build belongs to; `null` for a build it has no recipe for. */
  pinned_version: maybe(str),
  /** A newer version of the line, which no recipe has tried: an offer. */
  newer: maybe(NewerVersionSchema),
  /** The hardware or layer it runs on (`CUDA 13`, `CPU`). */
  runs_on: list(str),
  installed_ms: maybe(num),
  health: HealthSchema,
  /** Where a build of the product's own runs on this PC; `null` for any other and for one nobody asked. */
  compute: maybe(BuildComputeSchema),
  /** A model that runs on this build has answered on this PC (the speed history holds its output). */
  answered_here: flag,
});

/** The step of a guided manual setup, as the daemon detects it. */
export const GuidedStepSchema = z.object({
  id: str,
  done: flag,
  /** What was found (`WSL 2.6 with Ubuntu 24.04`), for a step that is done. */
  found: maybe(str),
});

export const GuidedSetupSchema = z.object({
  steps: list(GuidedStepSchema),
  /** The command of the install step, as the tested version is pinned. */
  command: maybe(str),
  /** The version that command installs, the route's tested version (vLLM's Linux pin; the native Windows pin may differ). */
  version: maybe(str),
});

/** One engine (a backend kind), as the daemon reads it. */
export const EngineBackendFactSchema = z.object({
  backend: str,
  /** The version a new install gets, the one this release has tried; `null` when it has no recipe on this system. */
  pinned_version: maybe(str),
  /**
   * Whether the product has a source of newer versions for this engine (a release feed that covers
   * it). `false`: nothing is looked up for this engine, so the screen must not claim of it that a
   * check found nothing newer.
   */
  newer_source: flag,
  /** Where it would run once set up (`WSL2`). */
  runs_on: list(str),
  guided: maybe(GuidedSetupSchema),
});

const FeedFactsObject = z.object({
  /** A check is running right now, or one waits behind it. */
  checking: flag,
  /** When the last check that wrote both documents ended, in Unix milliseconds; `null` while there is none. */
  checked_ms: maybe(num),
  /** When the next check may start, while this hour's share of checks is used up; `null` while one may start now. */
  retry_at_ms: maybe(num),
  /** The words of the last check that refused; `null` when the last one answered. */
  refused: maybe(str),
});

export type FeedFacts = z.output<typeof FeedFactsObject>;

/** What a document that says nothing of the checks reads as: nothing was looked up, and nothing refused. */
const NO_FEED: FeedFacts = { checking: false, checked_ms: null, retry_at_ms: null, refused: null };

/**
 * What the checks of the release feeds came to (`FeedFacts` of `engine_facts.rs`): whether one runs or
 * waits, when the last one that wrote both documents ended, when the next may start (GitHub's hourly
 * limit for this address) and the words of the last refusal. A document that says nothing of it (an
 * older shell) reads as no check and no refusal.
 */
export const FeedFactsSchema = FeedFactsObject.nullish().transform((value): FeedFacts => value ?? NO_FEED);

export const EngineFactsSchema = z.object({
  /** The opt-in: newer, untested versions appear as offers. Off by default. */
  offers_enabled: flag,
  /**
   * Whether the product has any source of newer versions. `false`: the switch has nothing behind it
   * however it stands, and the screen holds it back with the reason. A document that says nothing is
   * read as `false`.
   */
  offers_available: flag,
  builds: list(EngineBuildFactSchema),
  backends: list(EngineBackendFactSchema),
  /** What the checks of the release feeds came to; a document that says nothing of them reads as none. */
  feed: FeedFactsSchema,
  /**
   * Why the catalog does not load as the daemon loads it (for the logs; the window words its own sentence
   * and shows none of this text): the engines are then the ones the catalog file names. `null` when it loads.
   */
  configuration_error: maybe(str),
});

export type EngineBuildFact = z.output<typeof EngineBuildFactSchema>;
export type EngineBackendFact = z.output<typeof EngineBackendFactSchema>;
export type EngineFacts = z.output<typeof EngineFactsSchema>;
export type NewerVersion = z.output<typeof NewerVersionSchema>;
export type BuildCompute = z.output<typeof BuildComputeSchema>;
export type BuildSwitch = z.output<typeof BuildSwitchSchema>;
export type PlanFact = z.output<typeof InstallPlanSchema>;
export type GuidedSetup = z.output<typeof GuidedSetupSchema>;
export type BuildHealth = z.output<typeof EngineBuildFactSchema>['health'];

/** The plan as the `ProductAction` takes it. */
export function toInstallPlan(plan: z.output<typeof InstallPlanSchema>): InstallPlan {
  return plan;
}

// --- the API slice -----------------------------------------------------------------------------------

/**
 * The engine methods of `IbApi`: optional, because a shell that has no such command (an older one)
 * leaves them out. A window without them draws the screen from the product snapshot and disables
 * what needs them, each with its reason.
 */
export interface EnginesApi {
  facts(): Promise<EngineFacts>;
  /** Turns the offers of newer, untested versions on or off. */
  setOffers(enabled: boolean): Promise<void>;
  /**
   * Asks for a check of the release feeds now and answers with the facts as that check left them. The
   * shell waits for the check; requests that overlap are folded into one. Nothing is asked of the
   * network while the offers are off.
   */
  checkNow(): Promise<EngineFacts>;
}

// --- the engine of one row ---------------------------------------------------------------------

// Which of the registered runtimes can read a model's file (UI8). The filter is the product
// service's rule (`set_engine::row_format` and the support matrix in `src/product/service/
// set_engine.rs`): the row's kind always fits, another kind only when its declared
// `model_formats` — the rows this screen reads — name the format of the row's artifact. A format
// is read from the artifact's name: a `.ninfer` artifact, a GGUF file (plain, Strata's pack,
// PolyStrata's single file, by the row's kind), a `.ftw` artifact, a `.basalt` file, and anything
// else a model folder (an Edge0 row's is Edge0's released folder). The two derivations are pinned
// to each other by the tests on both sides.

/** The format code of the row's artifact, the code the support matrix names (`engines.format.<code>`). */
export function modelFormatCode(file: string, kind: string): string {
  const lower = file.toLowerCase();
  if (lower.endsWith('.ninfer')) return 'ninfer_artifact';
  if (lower.endsWith('.gguf')) {
    if (kind === 'strata') return 'gguf_pack';
    if (kind === 'polystrata') return 'gguf_single';
    return 'gguf';
  }
  if (lower.endsWith('.ftw')) return 'ftw_directory';
  if (lower.endsWith('.strata')) return 'strata_pack';
  if (lower.endsWith('.basalt')) return 'basalt_pack';
  if (kind === 'edge0') return 'edge0_folder';
  return kind === 'freetoken' ? 'ftw_directory' : 'hf_directory';
}

/** Whether `runtime` can read the row's file: same kind, or the kind declares the file's format. */
export function engineEligible(
  row: { readonly engine_family: string; readonly file: string },
  runtime: { readonly backend: string },
  support: ProductSnapshot['support'],
): boolean {
  if (runtime.backend === row.engine_family) return true;
  const entry = support.find((candidate) => candidate.backend === runtime.backend);
  if (entry === undefined) return false;
  return entry.model_formats.includes(modelFormatCode(row.file, row.engine_family));
}

export interface EngineOption {
  readonly id: string;
  /** The runtime's own label, as the Engines screen names it. */
  readonly label: string;
  readonly version: string;
  /** The kind word (`llama-cpp`), for the words of a refusal. */
  readonly backend: string;
  /** The runtime the row runs on today. */
  readonly current: boolean;
  /** This PC's facts say the program file is gone; the runtime is listed and disabled. */
  readonly programMissing: boolean;
}

/**
 * The runtimes the model page lists, in the snapshot's order: every runtime that can read the
 * row's file. The runtime the row runs on today is always listed, even when its program is gone —
 * it is where the model runs. `programMissing` names the ids whose facts report a missing program;
 * a window whose shell has no engine facts lists every runtime as usable and lets the service refuse.
 */
export function engineOptions(
  row: { readonly engine_family: string; readonly file: string },
  currentRuntime: string,
  runtimes: RuntimeRegistration[],
  support: ProductSnapshot['support'],
  programMissing: ReadonlyMap<string, boolean>,
): EngineOption[] {
  return runtimes
    .filter((runtime) => runtime.id === currentRuntime || engineEligible(row, runtime, support))
    .map((runtime) => ({
      id: runtime.id,
      label: runtime.label,
      version: runtime.version,
      backend: runtime.backend,
      current: runtime.id === currentRuntime,
      programMissing: programMissing.get(runtime.id) === true,
    }));
}
