// What the Engines screen draws, worked out from what the daemon serves: the product snapshot
// (registered runtimes, what each backend supports on this system, the catalog's models), the
// dashboard (which engines run right now, why one reports no speed), and, when the daemon has them,
// the engine facts (how far a build is tested, what is broken, the pinned versions, the offers).
// Pure: no React, no words. A test runs it over the scenarios and over a snapshot without facts.
import type { Dashboard, JobSnapshot, ProductSnapshot, RuntimeRegistration } from '../../api';
import type { BuildCompute, EngineBuildFact, EngineFacts, GuidedSetup, NewerVersion } from '../../api/engines';

export type FamilyId = 'llama' | 'strata' | 'polystrata' | 'edge0' | 'basalt' | 'ninfer' | 'vllm' | 'freetoken';

export interface FamilyDef {
  readonly id: FamilyId;
  /** The backend kinds (`BackendKind::as_str`) whose builds sit in the group. */
  readonly backends: readonly string[];
}

/** The groups of the screen, in the order of the mockup. Names and one-line descriptions are catalog words. */
export const FAMILIES: readonly FamilyDef[] = [
  { id: 'llama', backends: ['llama-cpp'] },
  { id: 'strata', backends: ['strata'] },
  { id: 'polystrata', backends: ['polystrata'] },
  { id: 'edge0', backends: ['edge0'] },
  { id: 'basalt', backends: ['basalt'] },
  { id: 'ninfer', backends: ['ninfer'] },
  { id: 'vllm', backends: ['vllm'] },
  { id: 'freetoken', backends: ['freetoken'] },
];

export type System = 'linux' | 'windows' | 'other';

/** How far a build is known; `unknown` is a window whose daemon has no facts to tell it. */
export type Verification = 'tested' | 'untested' | 'unverified' | 'unknown';

/** Why a build does not work. Known codes have words of their own; any other shows the daemon's sentence. */
export type Health = { readonly state: 'ok' } | { readonly state: 'broken'; readonly code: string; readonly subject: string; readonly detail: string };

/** What an engine says of its request figures. `unknown`: nobody has said. */
export type Telemetry =
  | { readonly state: 'reported' }
  | { readonly state: 'gap'; readonly code: string; readonly reason: string }
  | { readonly state: 'unknown' };

export type Update =
  /** The version this release pins, and it is not the installed one. Tested. */
  | { readonly kind: 'pinned'; readonly version: string }
  /** A newer upstream version that was not tried. An offer, shown only while offers are on. */
  | { readonly kind: 'offer'; readonly version: string; readonly newer: NewerVersion };

interface HardwareSupport {
  /** The product confirmed that none of the detected GPUs can run this engine. */
  readonly incompatibleGpu: boolean;
}

export interface Build extends HardwareSupport {
  readonly kind: 'build';
  /** The runtime id: the row's identity. */
  readonly key: string;
  readonly family: FamilyId;
  readonly runtime: RuntimeRegistration;
  /** `running`: a model of it is loaded right now. `idle`: installed, nothing runs on it. */
  readonly status: 'running' | 'idle' | 'broken';
  readonly verification: Verification;
  readonly health: Health;
  /** The daemon has facts about this build (or the dashboard showed its program gone): `health` is known, not assumed. */
  readonly healthKnown: boolean;
  readonly variant: string | null;
  readonly runsOn: readonly string[];
  readonly installedMs: number | null;
  /** Where it runs on this PC, when the product says (a llama.cpp build it installed): on the card, or on the processor and why, with the build to switch to. */
  readonly compute: BuildCompute | null;
  /** Models of the catalog that run on it; an archived card runs nowhere and is not one. */
  readonly models: number;
  readonly update: Update | null;
  readonly telemetry: Telemetry;
  /** The version a roll back restores, when the product service kept one. */
  readonly previous: string | null;
  /** The version this release pins for the engine, when known. */
  readonly pinned: string | null;
  /** Whether the product has a source of newer versions for this engine (a release feed that covers it). */
  readonly newerSource: boolean;
  /** A model that runs on this build has answered on this PC: "runs here" is a fact, not a hope. */
  readonly answeredHere: boolean;
}

/** An engine of the product with no build registered: the row says so and what it takes to set it up. */
export interface Missing extends HardwareSupport {
  readonly kind: 'missing';
  readonly key: string;
  readonly family: FamilyId;
  readonly backend: string;
  /** Models of the catalog that wait for it. */
  readonly waiting: number;
  /** The product service has a recipe for it on this system: it can be installed, not only adopted. */
  readonly installable: boolean;
  readonly pinned: string | null;
  /** Whether the product has a source of newer versions for this engine (a release feed that covers it). */
  readonly newerSource: boolean;
  readonly runsOn: readonly string[];
  readonly telemetry: Telemetry;
  /** The guided manual route, for an engine that cannot be installed on this system. */
  readonly guided: GuidedSetup | null;
  readonly requirements: readonly string[];
  readonly limitations: readonly string[];
  /**
   * An offer of the tested build **beside** the builds of a family that are the owner's own, not the
   * set-up of an engine that is not there at all: the row is an offer, so the head of the page does not
   * count it as a missing engine, and its words say what happens to the engine that is already there.
   */
  readonly beside: boolean;
}

export type Row = Build | Missing;

export interface Family {
  readonly def: FamilyDef;
  readonly rows: readonly Row[];
  /** The engine's official project page, as the product's support row of its first backend says; `null` where none is confirmed. */
  readonly projectUrl: string | null;
}

export interface Overview {
  readonly system: System;
  readonly families: readonly Family[];
  /** Whether the daemon told the facts; without them the screen says what it cannot tell. */
  readonly hasFacts: boolean;
  readonly offersEnabled: boolean;
  /** Whether the product has a source of newer versions at all; without one the switch is held back. */
  readonly offersAvailable: boolean;
  /** The catalog does not load as the daemon loads it, so the engines are the ones its own file names; the window says so. */
  readonly configurationUnreadable: boolean;
  /** Builds that are installed and work. */
  readonly ready: number;
  readonly needRepair: number;
  /** Families with no build at all. */
  readonly missing: readonly FamilyId[];
  /** Builds with something newer to take (tested first, offers when they are on). */
  readonly updates: number;
}

/** What the Engines screen reads of the dashboard: the rows that run, and the status of the one that does. */
export type ServedEngines = Pick<Dashboard, 'status' | 'models'>;

export interface Inputs {
  readonly product: ProductSnapshot;
  readonly dashboard: ServedEngines | null;
  readonly facts: EngineFacts | null;
}

export function systemOf(product: ProductSnapshot): System {
  const first = product.support[0]?.platform;
  if (first === 'linux' || first === 'windows' || first === 'other') return first;
  if (product.hardware.os === 'windows') return 'windows';
  return product.hardware.os === 'linux' ? 'linux' : 'other';
}

/**
 * The name each model of the running configuration goes by, by its catalog key, as the dashboard states
 * it. A key the dashboard does not list has no name the window knows, and is shown by its key.
 */
export function displayNames(dashboard: Pick<Dashboard, 'models'> | null): ReadonlyMap<string, string> {
  const names = new Map<string, string>();
  if (dashboard === null) return names;
  for (const row of dashboard.models.models) {
    const name = row.display_name.trim();
    names.set(row.key, name === '' ? row.key : name);
  }
  return names;
}

function familyOf(backend: string): FamilyDef | null {
  return FAMILIES.find((family) => family.backends.includes(backend)) ?? null;
}

/** The runtime ids a model runs on right now: the main model and the approval sidecar. */
function inUse(product: ProductSnapshot, dashboard: ServedEngines | null): ReadonlySet<string> {
  const runtimeOf = (model: string | null): string[] => {
    if (model === null) return [];
    const row = product.catalog.models.find((candidate) => candidate.key === model);
    return row === undefined ? [] : [row.runtime_id];
  };
  if (dashboard === null) return new Set();
  const { status } = dashboard;
  return new Set([
    ...(status.state === 'running' ? runtimeOf(status.model) : []),
    ...(status.approval.state === 'running' ? runtimeOf(status.approval.model) : []),
  ]);
}

/** A registered runtime whose program a model of it could not find: broken, from the dashboard alone. */
function lostProgram(product: ProductSnapshot, dashboard: ServedEngines | null): ReadonlyMap<string, string> {
  const lost = new Map<string, string>();
  if (dashboard === null) return lost;
  const registered = new Set(product.runtimes.map((runtime) => runtime.id));
  for (const row of dashboard.models.models) {
    const summary = product.catalog.models.find((candidate) => candidate.key === row.key);
    // A row with no program at all has no engine yet (it waits); one whose program is named and is not
    // there lost it.
    if (summary === undefined || !registered.has(summary.runtime_id) || row.backend_executable || row.backend_program === null) continue;
    lost.set(summary.runtime_id, row.backend_program);
  }
  return lost;
}

/** The gap the dashboard reports for the model that is running: all it says of any engine without facts. */
function reportedGap(product: ProductSnapshot, dashboard: ServedEngines | null): { runtime: string; code: string; reason: string } | null {
  const gap = dashboard?.status.request_telemetry.gap;
  const model = dashboard?.status.request_telemetry.model;
  if (gap === undefined || gap === null || model === undefined || model === null) return null;
  const runtime = product.catalog.models.find((candidate) => candidate.key === model)?.runtime_id;
  return runtime === undefined ? null : { runtime, code: gap.code, reason: gap.reason };
}

/**
 * What the kind declares about its request telemetry, as the product snapshot states it for
 * every backend: a source, or the reason it reports no speed. `unknown` when the shell does not say.
 */
function declaredTelemetry(product: ProductSnapshot, backend: string): Telemetry {
  const declared = product.support.find((candidate) => candidate.backend === backend)?.request_telemetry ?? null;
  if (declared === null) return { state: 'unknown' };
  if (declared.gap !== null) return { state: 'gap', code: declared.gap.code, reason: declared.gap.reason };
  return declared.source === null ? { state: 'unknown' } : { state: 'reported' };
}

function healthOf(fact: EngineBuildFact | undefined, lost: string | undefined): Health {
  if (fact?.health.state === 'broken') {
    return { state: 'broken', code: fact.health.code, subject: fact.health.subject, detail: fact.health.detail };
  }
  if (lost !== undefined) return { state: 'broken', code: 'program_missing', subject: lost, detail: '' };
  return { state: 'ok' };
}

/**
 * Whether the product has a source of newer versions for this engine: a release feed that covers it
 * (`newer_source` of the engine facts). An engine without one is not looked up at all, so the
 * window must not claim of it that a check found nothing newer.
 */
function newerSourceOf(facts: EngineFacts | null, backend: string): boolean {
  return facts?.backends.find((entry) => entry.backend === backend)?.newer_source ?? false;
}

/** Whether version `a` is newer than `b`, by their numbers; what follows a `+` names a commit, no order. */
function isNewerVersion(a: string, b: string): boolean {
  const numbers = (version: string) => (version.split('+')[0]?.match(/\d+/g) ?? []).map(Number);
  const [left, right] = [numbers(a), numbers(b)];
  const at = left.findIndex((value, index) => value !== (right[index] ?? -1));
  return at === -1 ? false : (left[at] ?? 0) > (right[at] ?? -1);
}

function updateOf(runtime: RuntimeRegistration, fact: EngineBuildFact | undefined, offersEnabled: boolean): Update | null {
  // An adopted build is the owner's: nothing here installs over it. A build with no pin is not on a
  // line this release has a recipe for, so there is nothing newer to say of it.
  const pinned = fact?.pinned_version ?? null;
  if (runtime.ownership !== 'managed' || pinned === null) return null;
  // A newer, untested version the person installed stays: the tested one is a way back, not an update.
  // Two commits of one version have no order: the engine's own feed knows which one is newer.
  const sameVersion = pinned.includes('+') && pinned.split('+')[0] === runtime.version.split('+')[0];
  if (pinned !== runtime.version && !sameVersion && !isNewerVersion(runtime.version, pinned)) return { kind: 'pinned', version: pinned };
  const newer = fact?.newer ?? null;
  if (offersEnabled && newer !== null && newer.version !== runtime.version) {
    return { kind: 'offer', version: newer.version, newer };
  }
  return null;
}

function buildOf(runtime: RuntimeRegistration, family: FamilyDef, inputs: Inputs, running: ReadonlySet<string>): Build {
  const { product, dashboard, facts } = inputs;
  const incompatibleGpu = hasIncompatibleGpu(product, runtime.backend);
  const fact = facts?.builds.find((candidate) => candidate.runtime_id === runtime.id);
  const lost = lostProgram(product, dashboard).get(runtime.id);
  const health = healthOf(fact, lost);
  const declared = declaredTelemetry(product, runtime.backend);
  const gap = reportedGap(product, dashboard);
  // A shell that states no declaration still knows the one engine that runs: its status names the gap.
  const telemetry = declared.state !== 'unknown' || gap?.runtime !== runtime.id ? declared : ({ state: 'gap', code: gap.code, reason: gap.reason } as const);
  const archived = new Set(dashboard?.models.models.filter((row) => row.availability === 'archived').map((row) => row.key));
  return {
    kind: 'build',
    incompatibleGpu,
    key: runtime.id,
    family: family.id,
    runtime,
    status: health.state === 'broken' ? 'broken' : running.has(runtime.id) ? 'running' : 'idle',
    verification: fact?.verification === undefined || fact.verification === 'unknown' ? 'unknown' : fact.verification,
    health,
    healthKnown: fact !== undefined || lost !== undefined,
    variant: fact?.variant ?? null,
    runsOn: fact?.runs_on ?? [],
    installedMs: fact?.installed_ms ?? null,
    compute: fact?.compute ?? null,
    models: product.catalog.models.filter((model) => model.runtime_id === runtime.id && !archived.has(model.key)).length,
    update: incompatibleGpu ? null : updateOf(runtime, fact, facts?.offers_enabled ?? false),
    telemetry,
    // The daemon keeps the revisions oldest first, and a roll back restores the newest.
    previous: runtime.previous.at(-1)?.version ?? null,
    pinned: fact?.pinned_version ?? null,
    newerSource: newerSourceOf(facts, runtime.backend),
    answeredHere: fact?.answered_here ?? false,
  };
}

function missingOf(family: FamilyDef, backend: string, inputs: Inputs, beside = false): Missing {
  const { product, facts } = inputs;
  const support = product.support.find((candidate) => candidate.backend === backend);
  const fact = facts?.backends.find((candidate) => candidate.backend === backend);
  const registered = new Set(product.runtimes.map((runtime) => runtime.id));
  return {
    kind: 'missing',
    incompatibleGpu: support?.hardware_compatibility === 'incompatible_gpu',
    key: `missing:${backend}`,
    family: family.id,
    backend,
    waiting: product.catalog.models.filter((model) => model.backend === backend && !registered.has(model.runtime_id)).length,
    installable: support?.install_available ?? false,
    pinned: fact?.pinned_version ?? null,
    newerSource: newerSourceOf(facts, backend),
    runsOn: fact?.runs_on ?? [],
    telemetry: declaredTelemetry(product, backend),
    guided: fact?.guided ?? null,
    requirements: support?.requirements ?? [],
    limitations: support?.limitations ?? [],
    beside,
  };
}

/** The backends of a family the product knows on this system, in the family's order. */
function knownBackends(family: FamilyDef, product: ProductSnapshot): readonly string[] {
  return family.backends.filter(
    (backend) =>
      product.support.some((entry) => entry.backend === backend && (entry.native_supported || entry.install_available || entry.hardware_compatibility === 'incompatible_gpu')) ||
      (backend === 'vllm' && systemOf(product) === 'windows') ||
      product.runtimes.some((runtime) => runtime.backend === backend),
  );
}

/** The backend of the family the product can install on this system: the first of its known backends with a recipe. */
function installableBackend(family: FamilyDef, product: ProductSnapshot): string | null {
  const installable = knownBackends(family, product).find(
    (backend) => product.support.some((entry) => entry.backend === backend && entry.install_available && entry.hardware_compatibility !== 'incompatible_gpu'),
  );
  return installable ?? null;
}

/**
 * The tested build **beside** your own: a family whose every build is the owner's own (a block of the
 * configuration) has no build this release looks after, and nothing it offers to update — so the screen
 * offers the version this release pins, as a row after the builds. Only where the product has a recipe
 * for that engine on this system and the facts name the version, and only where no build of the family
 * already has it. A family with a build Inference Brain installed is left to that build's own update.
 */
function besideOffer(family: FamilyDef, builds: readonly Build[], inputs: Inputs): Missing | null {
  if (builds.some((build) => build.runtime.ownership === 'managed')) return null;
  const backend = installableBackend(family, inputs.product);
  if (backend === null) return null;
  const pinned = inputs.facts?.backends.find((entry) => entry.backend === backend)?.pinned_version ?? null;
  if (pinned === null) return null;
  if (builds.some((build) => build.runtime.version === pinned)) return null;
  return missingOf(family, backend, inputs, true);
}

function familyRows(family: FamilyDef, inputs: Inputs, running: ReadonlySet<string>): Row[] {
  const { product } = inputs;
  const builds = product.runtimes
    .filter((runtime) => family.backends.includes(runtime.backend))
    .map((runtime) => buildOf(runtime, family, inputs, running));
  if (builds.length > 0) {
    const beside = besideOffer(family, builds, inputs);
    return beside === null ? builds : [...builds, beside];
  }
  // A family with no build shows one row for the engine to set up: the first of its backends that
  // the product can install, else the first it knows.
  const backend = installableBackend(family, product) ?? (knownBackends(family, product)[0] ?? null);
  return backend === null ? [] : [missingOf(family, backend, inputs)];
}

/** The support snapshot carries a positive incompatibility verdict only for confirmed hardware. */
export function hasIncompatibleGpu(product: ProductSnapshot, backend: string): boolean {
  return product.support.some((entry) => entry.backend === backend && entry.hardware_compatibility === 'incompatible_gpu');
}

/** Backend choices for adopting a local program in Engines or in setup. */
export function adoptableBackends(product: ProductSnapshot): readonly { readonly backend: string; readonly family: FamilyId }[] {
  return product.support.flatMap((entry) => {
    const family = familyOf(entry.backend);
    return family === null || !entry.native_supported || entry.hardware_compatibility === 'incompatible_gpu'
      ? []
      : [{ backend: entry.backend, family: family.id }];
  });
}

/** Everything the screen draws. */
export function overview(inputs: Inputs): Overview {
  const running = inUse(inputs.product, inputs.dashboard);
  const families = FAMILIES.map((def): Family => ({
    def,
    rows: familyRows(def, inputs, running),
    projectUrl: inputs.product.support.find((entry) => def.backends.includes(entry.backend))?.project_url ?? null,
  })).filter(
    (family) => family.rows.length > 0,
  );
  const builds = families.flatMap((family) => family.rows.filter((row): row is Build => row.kind === 'build'));
  return {
    system: systemOf(inputs.product),
    families,
    hasFacts: inputs.facts !== null,
    offersEnabled: inputs.facts?.offers_enabled ?? false,
    offersAvailable: inputs.facts?.offers_available ?? false,
    configurationUnreadable: inputs.facts?.configuration_error !== null && inputs.facts?.configuration_error !== undefined,
    ready: builds.filter((build) => !build.incompatibleGpu && build.status !== 'broken').length,
    needRepair: builds.filter((build) => !build.incompatibleGpu && build.status === 'broken').length,
    missing: families.filter((family) => family.rows.every((row) => row.kind === 'missing' && !row.incompatibleGpu)).map((family) => family.def.id),
    updates: builds.filter((build) => build.update !== null).length,
  };
}

// --- jobs -------------------------------------------------------------------------------------------

const RUNNING: readonly JobSnapshot['status'][] = ['queued', 'running'];

/**
 * The runtime or engine a running install belongs to, by what the job says of itself: "Install llama.cpp",
 * or the name with the version and the build the plan states ("Install Strata 0.1.57 (cuda13)").
 */
export function runningInstall(jobs: readonly JobSnapshot[], names: readonly string[]): JobSnapshot | null {
  const wanted = names.map((name) => `install ${name}`.toLowerCase());
  return (
    jobs.find((job) => {
      const label = job.label.toLowerCase();
      return RUNNING.includes(job.status) && wanted.some((own) => label === own || label.startsWith(`${own} `));
    }) ?? null
  );
}

/** The percent a job has done, whole, or `null` while it cannot say. */
export function percentOf(job: JobSnapshot): number | null {
  if (job.progress !== null) return Math.round(Math.min(1, Math.max(0, job.progress)) * 100);
  if (job.total_bytes !== null && job.total_bytes > 0) return Math.round((job.downloaded_bytes / job.total_bytes) * 100);
  return null;
}

/** The family of a row, by id. */
export function familyDef(id: FamilyId): FamilyDef {
  return FAMILIES.find((family) => family.id === id) ?? FAMILIES[0] ?? { id, backends: [] };
}

export { familyOf };
