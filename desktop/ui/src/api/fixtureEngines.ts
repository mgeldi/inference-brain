// The engines of the fixture build: the facts the daemon will serve (`engines.ts`), the system the
// product service reports (Linux or Windows), and the runtime actions that play out on timers the
// way the product service does (a plan found, an install with progress that can be cancelled, an
// adoption, a roll back, a removal), with the sentences it refuses with. Fixture-only: nothing here
// is in the production bundle.
import { IbError } from './api';
import { en } from '../i18n/en';
import type { BuildCompute, EngineBackendFact, EngineBuildFact, EngineFacts, FeedFacts, PlanFact } from './engines';
import type { LocatedRuntime, RuntimeCandidate } from './locate';
import type { Platform } from './fixtureOptions';
import { EngineRankingSchema } from './ranking';
import { isSourceBuilt, linuxSourceSupport, sourceBuildPlan, sourceBuildScript } from './fixtureSourceBuild';
import { archivesScript, strataPlan, strataRefusal, type StrataPc } from './fixtureStrataInstall';
import rankingWire from './wire/ranking.json';
import type { InstallPlan, JobSnapshot, ProductAction, ProductSnapshot, RuntimeRegistration } from './types';

/** The pace of an install: one tick moves the bar. */
export const INSTALL_TICK_MS = 450;
const INSTALL_TICKS = 8;
const DOWNLOAD_TICKS = 5;

type Support = ProductSnapshot['support'][number];

// --- the system -------------------------------------------------------------------------------------

/** `support_matrix()` of src/product/recipes.rs for Windows, over the Linux entries of a scenario. */
function windowsSupport(entry: Support, legacyWsl: boolean): Support {
  const install = !legacyWsl || entry.backend !== 'vllm';
  const note = en.engines.note;
  const requirements: Readonly<Record<string, string>> = {
    freetoken: note.freetokenWindowsCuda,
    ninfer: note.ninferWindowsCuda,
    polystrata: note.polyWindowsCuda,
    edge0: note.edge0Requirement,
    basalt: note.baselineWindows,
    strata: note.nvidiaStrataWindows,
    vllm: note.vllmWindowsCuda,
  };
  const limitations: Readonly<Record<string, readonly string[]>> = {
    strata: [note.strataRuntimeOnly],
    ninfer: [note.ninferWindowsModel],
    edge0: [note.edge0RuntimeOnly],
    // Basalt runs on one card architecture only, and its plan brings the Python the server runs under.
    basalt: [note.baselineBlackwellOnly, note.baselinePython],
  };
  const extra = limitations[entry.backend] ?? [];
  const requirement = requirements[entry.backend];
  return {
    ...entry,
    platform: 'windows',
    native_supported: install,
    install_available: install,
    requirements: requirement === undefined ? [] : [requirement],
    limitations: [note.untested, ...extra],
  };
}

/** The project page of each engine (`project_url` of src/backend_kind/capabilities.rs). The scenario files carry no address, so the fixture adds the engines' own. */
const PROJECT_PAGES: Readonly<Record<string, string>> = {
  'llama-cpp': 'https://github.com/ggml-org/llama.cpp',
  strata: 'https://github.com/Niko1221/Strata',
  polystrata: 'https://github.com/simplexai-labs/PolyStrata',
  edge0: 'https://github.com/Edge0-AI/Edge0',
  basalt: 'https://github.com/jesdga95/basalt',
  ninfer: 'https://github.com/Neroued/ninfer',
  vllm: 'https://github.com/vllm-project/vllm',
  freetoken: 'https://github.com/FlashML-org/FreeToken',
};

/**
 * The snapshot as the product service of `platform` reports it; Linux is what the scenarios hold.
 * The recommendation of Windows is the library's own, written by the Rust types for the fixture's
 * machine (`wire/ranking.json`, `engine_recommendation::wire_tests`).
 */
export function withPlatform(source: ProductSnapshot, platform: Platform, legacyWsl = false): ProductSnapshot {
  const product = { ...source, support: source.support.map((entry) => ({ ...entry, project_url: entry.project_url ?? PROJECT_PAGES[entry.backend] ?? null })) };
  // Linux builds Edge0 and NInfer from pinned source (`linux_source.rs`): the scenarios' entries say they cannot be installed.
  if (platform === 'linux') return { ...product, support: product.support.map(linuxSourceSupport) };
  return {
    ...product,
    hardware: { ...product.hardware, os: 'windows' },
    support: product.support.map((entry) => windowsSupport(entry, legacyWsl)),
    engine_ranking: EngineRankingSchema.parse(rankingWire.nvidia_windows),
  };
}

// --- the facts --------------------------------------------------------------------------------------

/** 24 October, 21 October and so on: midday, so that every time zone reads the same day. */
function day(month: number, date: number): number {
  return Date.UTC(2026, month - 1, date, 12);
}

const GUIDED_VERSION = '0.35.0';
const GUIDED_COMMAND = `pip install vllm==${GUIDED_VERSION}`;

interface BuildFacts extends Pick<EngineBuildFact, 'verification' | 'variant' | 'runs_on' | 'installed_ms'> {
  /** The version this release pins for the build's line; its own version when that is the one tried. */
  readonly pinned?: string;
  readonly offer?: boolean;
  readonly broken?: { readonly code: string; readonly subject: string };
}

/** What the daemon would read of each runtime of the scenarios. */
const BUILDS: Readonly<Record<string, BuildFacts>> = {
  'llama-cpp-b13465': { verification: 'tested', variant: null, runs_on: ['CUDA 13'], installed_ms: day(10, 24), pinned: 'b13465', offer: true },
  'llama-cpp-tq-0.3.1': { verification: 'tested', variant: 'KV turbo2–4', runs_on: ['CUDA 13'], installed_ms: null, pinned: 'tq-0.3.1' },
  'llama-cpp-mtp-fix': { verification: 'untested', variant: null, runs_on: ['CUDA 13'], installed_ms: null },
  // UI8: a configured fork the catalog names itself, and a managed build whose program is gone — the
  // model page lists both (the fork selectable, the missing one disabled with its words).
  'llama-cpp-turboquant': { verification: 'untested', variant: null, runs_on: ['CUDA 13'], installed_ms: null },
  'llama-cpp-b11574': {
    verification: 'unverified',
    variant: null,
    runs_on: [],
    installed_ms: null,
    broken: { code: 'program_missing', subject: '~/.local/share/inference-brain/runtimes/llama-cpp-b11574/bin/server' },
  },
  'strata-0.9.2': { verification: 'tested', variant: null, runs_on: ['CUDA 13'], installed_ms: day(10, 20), pinned: '0.9.2' },
  // The Strata the product installed on the demo PC: the line build A's Windows release pinned.
  'strata-0.1.57': { verification: 'tested', variant: null, runs_on: ['CUDA 13'], installed_ms: day(11, 11), pinned: '0.1.57' },
  'polystrata-0.9.2': { verification: 'tested', variant: null, runs_on: ['CUDA 13'], installed_ms: null, pinned: '0.9.2' },
  'ninfer-0.7.0': { verification: 'tested', variant: null, runs_on: ['CUDA 13'], installed_ms: day(10, 18), pinned: '0.7.0' },
  'ninfer-0.7.0-gsq': {
    verification: 'tested',
    variant: null,
    runs_on: ['CUDA 13'],
    installed_ms: null,
    pinned: '0.7.0-gsq',
    broken: { code: 'requirement_missing', subject: 'CUDA toolkit 13.0' },
  },
  'freetoken-0.4.1': { verification: 'tested', variant: null, runs_on: ['CPU', 'CUDA'], installed_ms: day(10, 21), pinned: '0.4.1' },
  'vllm-0.35.0': { verification: 'tested', variant: null, runs_on: ['CUDA 13'], installed_ms: null, pinned: '0.35.0' },
};

/** What the daemon reads of the configured builds (`facts=configured`): the rules cannot be read without starting a program, so none is verified. */
const CONFIGURED_BUILDS: Readonly<Record<string, BuildFacts>> = {
  'llama-cpp': { verification: 'unverified', variant: null, runs_on: [], installed_ms: null, pinned: 'b13465' },
  ninfer: { verification: 'unverified', variant: null, runs_on: [], installed_ms: null, pinned: '0.7.0' },
  'ninfer-gsq': { verification: 'unverified', variant: null, runs_on: [], installed_ms: null, pinned: '0.7.0' },
  strata: { verification: 'unverified', variant: null, runs_on: [], installed_ms: null, pinned: '0.9.2' },
  polystrata: { verification: 'unverified', variant: null, runs_on: [], installed_ms: null, pinned: '0.9.2' },
  edge0: { verification: 'unverified', variant: null, runs_on: [], installed_ms: null },
  basalt: { verification: 'unverified', variant: null, runs_on: [], installed_ms: null, pinned: '0.10.0' },
  freetoken: { verification: 'unverified', variant: null, runs_on: [], installed_ms: null, pinned: '0.4.1' },
  vllm: {
    verification: 'unverified',
    variant: null,
    runs_on: [],
    installed_ms: null,
    pinned: '0.35.0',
    broken: { code: 'program_missing', subject: '/opt/engines/vllm-env/.venv/bin/vllm' },
  },
};

function configuredBuild(id: string, backend: string, version: string, program: string): RuntimeRegistration {
  return { id, backend, label: id, version, program, runtime_dir: null, ownership: 'configured', source: null, integrity: null, previous: [] };
}

/**
 * The engines of a catalog written by hand (`facts=configured`): `[backends.*]` blocks, some of them set by the
 * machine overlay, and nothing installed or adopted through the product. Two of the versions are not stated by
 * any file, one differs from the tested one, one program is gone.
 */
const CONFIGURED: readonly RuntimeRegistration[] = [
  configuredBuild('llama-cpp', 'llama-cpp', 'b13465', '/opt/engines/llama/build/bin/llama-server'),
  configuredBuild('ninfer', 'ninfer', '0.7.0', '/opt/engines/ninfer/build/bin/ninfer-serve'),
  configuredBuild('ninfer-gsq', 'ninfer', '', '/opt/engines/ninfer-gsq/build/bin/ninfer-serve'),
  configuredBuild('strata', 'strata', '0.9.1', '/opt/engines/strata/.venv/bin/python'),
  configuredBuild('polystrata', 'polystrata', '0.9.2', '/opt/engines/polystrata/.venv/bin/python'),
  configuredBuild('edge0', 'edge0', '0.3.0', '/opt/engines/edge0/edge0-infer/build/cpu/bin/edge0-infer'),
  configuredBuild('basalt', 'basalt', '0.4.1', '/opt/engines/basalt/bin/basalt'),
  configuredBuild('freetoken', 'freetoken', '', '/opt/engines/freetoken/.venv/bin/python'),
  configuredBuild('vllm', 'vllm', '0.35.0', '/opt/engines/vllm-env/.venv/bin/vllm'),
];

/** The version of the owner's own Strata, in the PC of `?facts=configured&ownstrata=1`. */
const OWN_STRATA_VERSION = '0.1.55';

/**
 * `?facts=configured&ownstrata=N`: the owner's own Strata in a catalog that configures its engines —
 * one engine of their configuration at a version of their own, with `N` models of the catalog running
 * on it, and no PolyStrata. The PC behind the EN4 finding: the tested build belongs *beside* this
 * engine, and a removal of the engine is refused because models run on it. `1` is the PC of EN4 (the
 * model of the PolyStrata); a larger number gives it more of the catalog's models (EN5). `0` when the
 * page does not ask.
 */
export function ownStrata(search: string): number {
  const count = Number.parseInt(new URLSearchParams(search).get('ownstrata') ?? '', 10);
  return Number.isInteger(count) && count > 0 ? count : 0;
}

/**
 * `?facts=configured&installed=strata`: Inference Brain installed its tested Strata beside the
 * owner's own (EN5) — a managed build under its own id, registered with the label the plan gives it
 * (`Strata 0.9.2 (cuda13)`), with no model on it yet.
 */
export function installedStrata(search: string): boolean {
  return new URLSearchParams(search).get('installed') === 'strata';
}

/** The registered runtimes of a catalog that configures its engines; with `own`, one Strata of the owner's version; with `installed`, the tested Strata beside it. */
function configuredRuntimes(own: boolean, installed: boolean): RuntimeRegistration[] {
  const configured = own
    ? CONFIGURED.filter((runtime) => runtime.backend !== 'polystrata').map((runtime) =>
        runtime.backend === 'strata' ? { ...runtime, version: OWN_STRATA_VERSION } : runtime,
      )
    : [...CONFIGURED];
  if (!installed) return configured;
  const version = PINNED.strata ?? '0.0.0';
  return [...configured, registered(strataPlan(`strata-${version}`, version, undefined), undefined)];
}

/** The order in which the owner's Strata takes the catalog's models: the PolyStrata one first, then the processor-light ones. */
const STRATA_TAKES = ['polystrata', 'freetoken', 'vllm', 'llama-cpp'];

/** The keys of the `count` models that run on the owner's Strata: they are Strata's now, kind and runtime. */
function strataKeys(models: ProductSnapshot['catalog']['models'], count: number): ReadonlySet<string> {
  const rank = (backend: string): number => {
    const at = STRATA_TAKES.indexOf(backend);
    return at === -1 ? STRATA_TAKES.length : at;
  };
  return new Set([...models].sort((left, right) => rank(left.backend) - rank(right.backend)).slice(0, count).map((model) => model.key));
}

/**
 * The product of a PC whose catalog defines its engines itself (`facts=configured`): those engines are the
 * registered runtimes, and the models run on them by the kind's own id (`BackendKind::default_runtime_id`).
 * With `own` (the page's `?ownstrata=N`, or `true` for one), the Strata of that PC is the owner's own, at a
 * version of its own, and `N` models of the catalog run on it as Strata models (the first is the model of the
 * PolyStrata, which that PC does not have). With `installed` (`?installed=strata`), the tested Strata is
 * registered beside it.
 */
export function withConfigured(product: ProductSnapshot, facts: string, own: boolean | number = false, installed = false): ProductSnapshot {
  if (facts !== 'configured' && facts !== 'unreadable') return product;
  const count = own === true ? 1 : own === false ? 0 : own;
  const strata = strataKeys(product.catalog.models, count);
  const models = product.catalog.models.map((model) =>
    strata.has(model.key) ? { ...model, backend: 'strata', runtime_id: 'strata' } : { ...model, runtime_id: model.backend },
  );
  return { ...product, runtimes: configuredRuntimes(count > 0, installed), catalog: { ...product.catalog, models } };
}

/** What the fixture's release pins for each backend: the facts' `pinned_version`, one source. */
export const PINNED: Readonly<Record<string, string>> = {
  'llama-cpp': 'b13465',
  strata: '0.9.2',
  polystrata: '0.2.20-poly.16',
  edge0: '0.3.2',
  basalt: '0.10.0',
  ninfer: '0.7.0',
  vllm: '0.35.0',
  freetoken: '0.4.1',
};

/** The plan of a newer, untested llama.cpp: the one offer of the fixtures. */
function newerLlama(): EngineBuildFact['newer'] {
  return { version: 'b6912', plan: installPlan('llama-cpp-b13465', 'llama-cpp', 'llama.cpp', 'b6912', 'linux') };
}

const GUIDED_STEPS = [
  { id: 'wsl', done: true, found: 'WSL 2.6 with Ubuntu 24.04' },
  { id: 'gpu', done: true, found: 'Driver 581.42, CUDA 13' },
  { id: 'install', done: false, found: null },
  { id: 'check', done: false, found: null },
] as const;

const WINDOWS_PINS: Readonly<Record<string, string>> = {
  strata: '0.1.84',
  polystrata: '0.2.20-poly.16',
  edge0: '0.3.1',
  ninfer: '0.9.1',
  freetoken: '0.2.5+g8a920adc1',
  vllm: '0.34.0',
};

function pinnedVersion(backend: string, platform: Platform): string | null {
  return (platform === 'windows' ? WINDOWS_PINS[backend] : undefined) ?? PINNED[backend] ?? null;
}

function backendFacts(entry: Support, platform: Platform, feed: boolean): EngineBackendFact {
  const { backend } = entry;
  const windowsVllm = backend === 'vllm' && platform === 'windows' && !entry.install_available;
  return {
    backend,
    pinned_version: pinnedVersion(backend, platform),
    // The product's feeds cover llama.cpp's stable releases and the release archives of Basalt and
    // Strata (and of NInfer on Windows); every other engine has no source.
    newer_source:
      feed &&
      (backend === 'llama-cpp' ||
        backend === 'basalt' ||
        backend === 'strata' ||
        (backend === 'ninfer' && platform === 'windows')),
    runs_on: windowsVllm ? ['WSL2'] : backend === 'vllm' ? [platform === 'windows' ? 'CUDA 13.2' : 'CUDA 13'] : [],
    guided: windowsVllm ? { steps: GUIDED_STEPS.map((step) => ({ ...step })), command: GUIDED_COMMAND, version: GUIDED_VERSION } : null,
  };
}

/**
 * Where a llama.cpp build of the product's own runs, as `engine_facts::compute` reads it (`facts=cpubuild`
 * of the fixture, a PC with a card): a build whose folder carries a GPU build is on the card, any other
 * is the processor build, and the PC could run CUDA.
 */
function computeOf(runtime: RuntimeRegistration): BuildCompute | null {
  // The main line of llama.cpp that the product installed; a fork's build (`variant`) is the owner's business.
  if (runtime.backend !== 'llama-cpp' || runtime.ownership !== 'managed' || (BUILDS[runtime.id]?.variant ?? null) !== null) return null;
  if (/-(cuda|vulkan)/.test(runtime.runtime_dir ?? '')) return { on: 'gpu', why: null, switch: null, optional: null };
  // The build the PC offers is the kept one when the newest revision is it (the person rolled back from it).
  const kept = (runtime.previous.at(-1)?.runtime_dir ?? '').includes('-cuda');
  return { on: 'processor', why: 'cpu_build', switch: { kind: 'cuda', variant: 'cuda-13.4', kept }, optional: null };
}

/**
 * `?offers=none`: a release feed that exists and names nothing newer, so the Versions card can show
 * what a check that found nothing looks like. `?offers=slow`: a feed with an offer, where writing the
 * setting and reading the facts back takes three quarters of a second, which is the window's busy
 * state. Fixture-only; the default is the feed that answers at once and has an offer.
 */
export function offersMode(search: string): 'found' | 'none' | 'slow' {
  const word = new URLSearchParams(search).get('offers');
  return word === 'none' || word === 'slow' ? word : 'found';
}

/** When the fixture's last check of the release feeds ended: a fixed moment, so a test can say what the card shows. */
const CHECKED_MS = 1_700_000_000_000;

/**
 * What the product would read of the engines of `product`, with the offers on or off. `feed` is
 * whether anything names newer versions at all; without one, nothing is offered however the switch
 * stands (the product has no such source today). `offersFound` is what a feed that exists answers:
 * `false` is a check that found nothing newer (`?offers=none`), which the card says in words.
 * `feedState` says what the checks came to, over the answer of a feed that was looked up.
 */
export function engineFacts(product: ProductSnapshot, platform: Platform, offers: boolean, feed = true, cpuBuilds = false, unreadable = false, offersFound = true, feedState: Partial<FeedFacts> = {}): EngineFacts {
  const builds = product.runtimes.map((runtime): EngineBuildFact => {
    const known = BUILDS[runtime.id] ?? CONFIGURED_BUILDS[runtime.id];
    const health: EngineBuildFact['health'] =
      known?.broken === undefined
        ? { state: 'ok', code: '', subject: '', detail: '' }
        : { state: 'broken', code: known.broken.code, subject: known.broken.subject, detail: '' };
    const compute = cpuBuilds ? computeOf(runtime) : null;
    return {
      runtime_id: runtime.id,
      verification: known?.verification ?? 'unverified',
      variant: known?.variant ?? null,
      pinned_version: known?.pinned ?? null,
      newer: feed && offersFound && known?.offer === true ? newerLlama() : null,
      runs_on: compute?.on === 'processor' ? ['CPU'] : (known?.runs_on ?? []),
      installed_ms: known?.installed_ms ?? null,
      health,
      compute,
      answered_here: false,
    };
  });
  const backends = product.support.map((entry) => backendFacts(entry, platform, feed));
  const checks: FeedFacts = { checking: false, checked_ms: feed ? CHECKED_MS : null, retry_at_ms: null, refused: null, ...feedState };
  return { offers_enabled: offers, offers_available: feed, builds, backends, feed: checks, configuration_error: unreadable ? 'the machine overlay has a key the loader refuses' : null };
}

// --- plans ------------------------------------------------------------------------------------------

/** A plan for `version` of `backend`, filed under the runtime `id` it would replace. */
export function installPlan(
  id: string,
  backend: string,
  label: string,
  version: string,
  platform: 'linux' | 'windows',
): PlanFact {
  if (backend === 'polystrata' && platform === 'linux') {
    const release = 'https://github.com/simplexai-labs/PolyStrata/releases/download/v0.2.20-poly.16';
    const parts = [
      { url: 'https://github.com/Niko1221/Strata/releases/download/v0.2.35/strata-control-0.1.85-linux-x86_64.tar.gz', bytes: 96_941_706 },
      { url: 'https://codeload.github.com/simplexai-labs/PolyStrata/zip/bb3381bda362cfac82dd15ae5ff791f95672f9ce', bytes: 65_671_775 },
      { url: `${release}/strata-poly-linux-x64-cuda13-5b8b827ef8390f97.tar.gz`, bytes: 152_430_133 },
    ];
    return {
      id, backend, label, version, platform, architecture: 'x86_64',
      source: { kind: 'archives', executable: 'python/bin/python3', parts },
      known_download_bytes: parts.reduce((sum, file) => sum + file.bytes, 0),
      requirements: [en.engines.note.polyLinux], validation_args: [], build: null, variant: null,
    };
  }
  const python = backend === 'vllm' || backend === 'freetoken';
  return {
    id,
    backend,
    label,
    version,
    platform,
    architecture: 'x86_64',
    source: python
      ? {
          kind: 'python_environment',
          python: '/usr/bin/python3.12',
          packages: [`${backend}==${version}`],
          executable: backend === 'vllm' ? 'bin/vllm' : 'bin/python',
          lock: { id: `${backend}-${version}-linux-x86_64`, sha256: '0'.repeat(64) },
        }
      : {
          kind: 'archive',
          url: `https://downloads.example.org/${backend}/${version}/${backend}-${version}-linux-x64.tar.gz`,
          sha256: '0'.repeat(64),
          format: 'tar_gz',
          executable: 'bin/server',
          required_files: [],
          strip_components: 1,
        },
    validation_args: ['--version'],
    known_download_bytes: python ? null : 31_457_280,
    requirements: python
      ? [
          backend === 'vllm' ? 'Python 3.11 to 3.14 must be installed on this PC.' : 'Python 3.10 to 3.13 must be installed on this PC.',
          'The install downloads the engine and the NVIDIA libraries it needs from the Python package index (PyPI). That is several gigabytes.',
          'The engine gets its own Python environment in Inference Brain’s data folder; your own Python stays as it is.',
        ]
      : ['A GPU runtime may improve performance.'],
    build: null,
    variant: null,
  };
}

/**
 * The plan of llama.cpp for the fixture's PC, as the library's `llama_build::choose` would make it
 * (src/product/recipes/llama_build.rs): the CUDA build for an NVIDIA card on Linux, the Vulkan build
 * for a card on Windows, the processor build for a PC without a card; the size is the release file's.
 */
function llamaPlan(host: EngineHost, id: string, version: string, named: string | null): PlanFact {
  const plan = installPlan(id, 'llama-cpp', 'llama.cpp', version, host.platform === 'windows' ? 'windows' : 'linux');
  const card = host.product().hardware.gpu.length > 0;
  const chosen = !card ? 'cpu' : host.platform === 'windows' ? 'vulkan' : 'cuda-13.4';
  const variant = named ?? chosen;
  // A build that is the choice says why it is, named or not; any other that was named was asked for.
  const asked = (why: NonNullable<PlanFact['build']>['why']): NonNullable<PlanFact['build']>['why'] => (variant === chosen ? why : 'requested');
  const base = { ...plan, label: `llama.cpp ${variant} (${version})`, variant };
  if (variant === 'cpu') return { ...base, known_download_bytes: 22_686_210, build: { kind: 'cpu', why: asked('no_card') } };
  if (variant === 'vulkan') return { ...base, known_download_bytes: 37_345_851, build: { kind: 'vulkan', why: asked('card_vulkan') } };
  return {
    ...base,
    known_download_bytes: 163_957_335,
    requirements: ['NVIDIA driver 580 or newer and the CUDA 13.4 runtime libraries or newer (libcudart.so.13, libcublas.so.13) on the PC.'],
    build: { kind: 'cuda', why: asked('nvidia_cuda') },
  };
}

const LABELS: Readonly<Record<string, string>> = {
  'llama-cpp': 'llama.cpp',
  strata: 'Strata',
  polystrata: 'PolyStrata',
  edge0: 'Edge0',
  basalt: 'Basalt',
  ninfer: 'NInfer',
  vllm: 'vLLM',
  freetoken: 'FreeToken',
};

/** The kind's display label, as the model list rows name it. */
export function kindLabel(backend: string): string {
  return LABELS[backend] ?? backend;
}

/**
 * Whether this PC's engine facts report the program of runtime `id` as gone. The same reading the
 * Engines screen shows as `Program missing`, and the one the fixture's `set_model_engine` refuses
 * with — so fixture-green is real-green (`src/product/service/set_engine.rs` checks the file).
 */
export function isProgramMissing(id: string): boolean {
  return BUILDS[id]?.broken?.code === 'program_missing';
}

// --- the look in a folder ---------------------------------------------------------------------------

/** The file name of each engine's program (`EngineAdapter::program` of the library), on Linux. */
const PROGRAMS: Readonly<Record<string, string>> = {
  'llama-cpp': 'llama-server',
  ninfer: 'ninfer-serve',
  vllm: 'vllm',
  freetoken: 'python',
  strata: 'python',
  polystrata: 'python',
  edge0: 'edge0-infer',
  basalt: 'basalt',
};

/** The folder below an engine's folder that holds its program in the fixture's synthetic installs. */
const PROGRAM_FOLDER: Readonly<Record<string, string>> = {
  'llama-cpp': 'build/bin',
  ninfer: 'bin',
  vllm: '.venv/bin',
  freetoken: '.venv/bin',
  strata: '.venv/bin',
  polystrata: '.venv/bin',
  edge0: 'edge0-infer/build/cpu/bin',
  basalt: 'bin',
};

/** The engines whose registration keeps the folder that holds their Python environment as its runtime directory. */
const KEEPS_HOLDER = new Set(['strata', 'polystrata']);

/** The engines whose registration keeps the Python environment itself as its runtime directory. */
const KEEPS_ENVIRONMENT = new Set(['vllm', 'freetoken']);

/** The engines whose program is the interpreter of a Python environment. */
const IN_ENVIRONMENT = new Set(['freetoken', 'strata', 'polystrata']);

/** The build number the fixture's llama.cpp programs print. */
const READ_BUILD = 'b7001';

/**
 * The version the library reads for every engine but llama.cpp (whose programs print a build, `READ_BUILD`):
 * from the files of the folder (a build record, the metadata of a package, the project of a source tree,
 * the commit of a checkout) and, when they state none, from the program's own `--version`.
 */
const READ_VERSION: Readonly<Record<string, string>> = {
  strata: '0.1.44',
  polystrata: '0.1.44',
  edge0: '0.3.2',
  basalt: '0.4.1',
  ninfer: '0.3.1',
  vllm: '0.11.0',
  freetoken: '0.1.3',
};

/** How long the `slow` folder takes to answer, so that a second pick can overtake it. */
const SLOW_MS = 400;

/** `path` without its last `levels` parts. */
function above(path: string, levels: number): string {
  return path.split('/').slice(0, -levels).join('/');
}

/** The registration of `program`: its runtime directory is the folder that holds the environment, the environment itself, or the program's own folder. */
function candidate(backend: string, program: string, version: string | null): RuntimeCandidate {
  const read = version === null ? null : backend === 'llama-cpp' ? version : (READ_VERSION[backend] ?? null);
  const levels = KEEPS_HOLDER.has(backend) ? 3 : KEEPS_ENVIRONMENT.has(backend) ? 2 : 1;
  return { program, runtime_dir: above(program, levels), version: read };
}

/**
 * What the library answers for `path`, by the last part of the path (the fixture has no disk):
 * `missing` is a path that is not there (a rejected call), `empty` a folder with no program, `several`
 * a folder with three, `unread` one whose version the program does not state, `huge` a folder the
 * search did not reach the end of, `cutfound` one it did not reach the end of after it found a
 * program, `locked` one whose program cannot be run, `busy` one searched while
 * a model runs (no version read), `waiting` one searched before the background service has settled
 * (no version read), `slow` one that answers late; `python3` is the system's interpreter picked as a
 * file, which no environment holds, so it is left out; a name that is an engine's program file is a
 * picked file (read for its version only when it has the engine's own name), and any other name is a
 * folder with one program.
 */
export function locateRuntime(backend: string, path: string): Promise<LocatedRuntime> {
  const name = PROGRAMS[backend] ?? 'server';
  const last = path.slice(path.lastIndexOf('/') + 1);
  const base = {
    path,
    expects: IN_ENVIRONMENT.has(backend) ? ('environment' as const) : ('program' as const),
    expected: [name],
    more: false,
    cut: false,
    blocked: false,
    outside_environment: false,
    version_held: null,
  };
  if (last === 'missing') return Promise.reject(new IbError('refused', `cannot look at ${path}: No such file or directory (os error 2)`));
  if (last === 'python3') {
    return Promise.resolve({ ...base, picked: 'file', candidates: [], blocked: true, outside_environment: true });
  }
  if (Object.values(PROGRAMS).includes(last) || last.endsWith('-server')) {
    return Promise.resolve({ ...base, picked: 'file', candidates: [candidate(backend, path, last === name ? READ_BUILD : null)] });
  }
  const at = (relative: string, version: string | null): RuntimeCandidate => candidate(backend, `${path}/${relative}/${name}`, version);
  const home = PROGRAM_FOLDER[backend] ?? 'bin';
  const folder = { ...base, picked: 'folder' as const };
  switch (last) {
    case 'empty':
      return Promise.resolve({ ...folder, candidates: [] });
    case 'huge':
      return Promise.resolve({ ...folder, candidates: [], cut: true });
    case 'cutfound':
      return Promise.resolve({ ...folder, candidates: [at(home, READ_BUILD)], cut: true });
    case 'locked':
      return Promise.resolve({ ...folder, candidates: [], blocked: true });
    case 'busy':
      return Promise.resolve({ ...folder, candidates: [at(home, null)], version_held: 'model' });
    case 'waiting':
      return Promise.resolve({ ...folder, candidates: [at(home, null)], version_held: 'waiting' });
    case 'several':
      return Promise.resolve({ ...folder, candidates: [at('bin', READ_BUILD), at('llama-b6871', 'b6871'), at('build/bin/Release', null)] });
    case 'slow':
      return new Promise((resolve) => {
        setTimeout(() => {
          resolve({ ...folder, candidates: [at(home, 'b1111')] });
        }, SLOW_MS);
      });
    default:
      return Promise.resolve({ ...folder, candidates: [at(home, last === 'unread' ? null : READ_BUILD)] });
  }
}

// --- the actions ------------------------------------------------------------------------------------

/** What the fixture lends the engine actions: the state they change and the timers they run on. */
export interface EngineHost {
  readonly platform: Platform;
  product(): ProductSnapshot;
  /** Replaces the runtimes and tells the window. */
  setRuntimes(runtimes: readonly RuntimeRegistration[]): void;
  newJob(label: string, status: JobSnapshot['status']): JobSnapshot;
  patchJob(id: string, patch: Partial<JobSnapshot>): void;
  jobStatus(id: string): JobSnapshot['status'] | null;
  later(milliseconds: number, work: () => void): void;
  /** The PC Strata's recipe is asked about (`?strata=`, `fixtureStrataInstall.ts`); the ordinary one when absent. */
  readonly strata?: StrataPc;
  /** The words the scenario scripted for the next mutation (`refuseNext`) and the `result` it gave the failed job, once; `null` when none. A scripted rejection throws. */
  refusal(): { readonly words: string; readonly result: unknown } | null;
}

const STAGES: readonly JobSnapshot['stage'][] = [
  'downloading',
  'downloading',
  'downloading',
  'downloading',
  'downloading',
  'verifying',
  'extracting',
  'installing',
];

function fail(host: EngineHost, label: string, refusal: { readonly words: string; readonly result: unknown }): string {
  const job = host.newJob(label, 'failed');
  host.patchJob(job.id, { error: refusal.words, message: refusal.words, result: refusal.result });
  return job.id;
}

/** The folder an install goes into: the version, and the build beside it for any but the processor build (`InstallPlan::folder`). */
function folderOf(plan: InstallPlan): string {
  return plan.variant === null || plan.variant === undefined || plan.variant === 'cpu' ? plan.version : `${plan.version}-${plan.variant}`;
}

function programOf(plan: InstallPlan, id: string = plan.id): string {
  return `~/.local/share/inference-brain/runtimes/${id}/${folderOf(plan)}/bin/server`;
}

function registered(plan: InstallPlan, existing: RuntimeRegistration | undefined, id: string = plan.id): RuntimeRegistration {
  // The daemon keeps the revisions oldest first, and a roll back restores the newest.
  const previous = existing === undefined ? [] : [{ version: existing.version, program: existing.program, runtime_dir: existing.runtime_dir, source: existing.source, integrity: existing.integrity }];
  return {
    id,
    backend: plan.backend,
    // As the product registers it (`runtime_actions.rs`): the plan's own label, `Strata 0.9.2 (cuda13)`.
    label: existing?.label ?? plan.label,
    version: plan.version,
    program: programOf(plan, id),
    runtime_dir: `~/.local/share/inference-brain/runtimes/${id}/${folderOf(plan)}`,
    ownership: 'managed',
    source: `archive:${plan.backend}/${plan.version}`,
    integrity: 'sha256:' + '0'.repeat(64),
    previous: existing?.ownership === 'managed' ? [...existing.previous, ...previous] : existing?.previous ?? [],
  };
}

/** What the job says at each step of an install of one download: the stage, the bytes of the one file and the fraction of the whole. */
function singleScript(plan: InstallPlan): readonly Partial<JobSnapshot>[] {
  const total = plan.known_download_bytes;
  return STAGES.map((stage, tick) => ({
    stage,
    progress: (tick + 1) / (INSTALL_TICKS + 1),
    downloaded_bytes: total === null ? 0 : Math.round((total * Math.min(tick + 1, DOWNLOAD_TICKS)) / DOWNLOAD_TICKS),
    total_bytes: total,
    message: stage,
  }));
}

/** An install of `plan` under the registration `runtime` names, or under the plan's own id without one. */
function install(host: EngineHost, plan: InstallPlan, runtime: string | null): string {
  const id = runtime ?? plan.id;
  const job = host.newJob(`Install ${plan.label}`, 'running');
  const total = plan.known_download_bytes;
  const script = archivesScript(plan) ?? sourceBuildScript(plan) ?? singleScript(plan);
  const step = (tick: number): void => {
    if (host.jobStatus(job.id) !== 'running') return;
    const patch = script[tick];
    if (patch === undefined) {
      const current = host.product().runtimes;
      const existing = current.find((candidate) => candidate.id === id);
      const next = registered(plan, existing, id);
      host.setRuntimes(existing === undefined ? [...current, next] : current.map((candidate) => (candidate.id === id ? next : candidate)));
      host.patchJob(job.id, {
        status: 'succeeded',
        stage: 'complete',
        progress: 1,
        downloaded_bytes: total ?? 0,
        message: `${plan.label} installed and checked; no model was loaded`,
        result: { runtime: id, version: plan.version, program: next.program },
      });
      return;
    }
    host.patchJob(job.id, patch);
    host.later(INSTALL_TICK_MS, () => {
      step(tick + 1);
    });
  };
  host.later(INSTALL_TICK_MS, () => {
    step(0);
  });
  return job.id;
}

function adopt(host: EngineHost, registration: RuntimeRegistration): string {
  const label = `Adopt ${registration.backend} runtime`;
  if (registration.program.endsWith('/missing') || registration.program.includes('/gone/')) {
    return fail(host, label, { words: `runtime executable ${registration.program} does not exist`, result: null });
  }
  const job = host.newJob(label, 'succeeded');
  const adoptedRegistration: RuntimeRegistration = {
    ...registration,
    ownership: 'adopted',
    source: registration.source ?? 'user-selected existing installation',
  };
  const rest = host.product().runtimes.filter((runtime) => runtime.id !== registration.id);
  host.setRuntimes([...rest, adoptedRegistration]);
  host.patchJob(job.id, { message: 'Existing runtime adopted; files were left in place', result: { runtime: registration.id } });
  return job.id;
}

function rollback(host: EngineHost, id: string): string {
  const label = `Roll back runtime ${id}`;
  const current = host.product().runtimes;
  const target = current.find((runtime) => runtime.id === id);
  // A block of the configuration is in no state file: the service finds nothing to roll back.
  if (target === undefined || target.ownership === 'configured') return fail(host, label, { words: `runtime \`${id}\` is not registered`, result: null });
  const last = target.previous.at(-1);
  const older = target.previous.slice(0, -1);
  if (last === undefined) return fail(host, label, { words: `runtime \`${id}\` has no previous revision`, result: null });
  const restored: RuntimeRegistration = {
    ...target,
    version: last.version,
    program: last.program,
    runtime_dir: last.runtime_dir,
    source: last.source,
    integrity: last.integrity,
    // The build that was current is the revision the next roll back restores: a roll back is undone by one.
    previous: [...older, { version: target.version, program: target.program, runtime_dir: target.runtime_dir, source: target.source, integrity: target.integrity }],
  };
  const job = host.newJob(label, 'succeeded');
  host.setRuntimes(current.map((runtime) => (runtime.id === id ? restored : runtime)));
  host.patchJob(job.id, { message: 'Previous runtime revision restored' });
  return job.id;
}

/** How many of the rows the in-use refusal names, as `ProductError::RuntimeInUse` names them. */
const NAMED_ROWS = 5;

/** The rows of the fixture's catalog that run on runtime `id`, in the catalog's order. */
function rowsOn(product: ProductSnapshot, id: string): string[] {
  return product.catalog.models.filter((model) => model.runtime_id === id).map((model) => model.key);
}

/** The in-use refusal's words, as the service words them: the rows it names, then the count of the rest. */
function inUseWords(id: string, rows: readonly string[]): string {
  const named = rows.slice(0, NAMED_ROWS);
  const more = rows.length - named.length;
  const list = `${named.join(', ')}${more > 0 ? ` and ${String(more)} more` : ''}`;
  return `runtime \`${id}\` is still used by ${rows.length === 1 ? 'the model' : 'the models'} ${list}`;
}

/**
 * A removal, refused for the same cases as the product service and with the same words: nothing of
 * that id (`not registered`), a model row runs on it (the rows named, `runtime_in_use`), the files of
 * an engine of the configuration asked for (`configured_files`). A configured engine loses its entry
 * and nothing else; a registration loses its registration.
 */
function remove(host: EngineHost, id: string, deleteFiles: boolean): string {
  const label = `Remove runtime ${id}`;
  const product = host.product();
  const runtime = product.runtimes.find((candidate) => candidate.id === id);
  if (runtime === undefined) {
    return fail(host, label, { words: `runtime \`${id}\` is not registered`, result: null });
  }
  const rows = rowsOn(product, id);
  if (rows.length > 0) {
    return fail(host, label, {
      words: inUseWords(id, rows),
      result: { error_code: 'runtime_in_use', models: rows.slice(0, NAMED_ROWS), total: rows.length },
    });
  }
  if (deleteFiles && runtime.ownership === 'configured') {
    return fail(host, label, {
      words: `\`${id}\` is an engine of your configuration: its files are yours, so they are not deleted here; remove the entry and leave the files`,
      result: { error_code: 'configured_files' },
    });
  }
  const configured = runtime.ownership === 'configured';
  const job = host.newJob(label, 'succeeded');
  host.setRuntimes(product.runtimes.filter((candidate) => candidate.id !== id));
  host.patchJob(
    job.id,
    configured
      ? { message: `Removed from the configuration: the entry of \`${id}\` is gone; its files were left where they are`, result: { runtime: id, files_deleted: false } }
      : { message: 'Runtime registration removed' },
  );
  return job.id;
}

function findPlan(host: EngineHost, backend: string, variant: string | null): string {
  const label = `Prepare ${backend} recipe`;
  const refused = strataRefusal(backend, host.strata);
  if (refused !== null) return fail(host, label, refused);
  const existing = host.product().runtimes.find((runtime) => runtime.backend === backend && runtime.ownership === 'managed');
  const version = pinnedVersion(backend, host.platform) ?? '0.0.0';
  const id = existing?.id ?? `${backend}-${version}`;
  const plan =
    backend === 'llama-cpp'
      ? llamaPlan(host, id, version, variant)
      : backend === 'strata'
        ? strataPlan(id, version, host.strata, host.platform)
        : host.platform === 'linux' && isSourceBuilt(backend)
          ? sourceBuildPlan(id, backend, version)
          : installPlan(id, backend, LABELS[backend] ?? backend, version, host.platform);
  const job = host.newJob(label, 'succeeded');
  host.patchJob(job.id, { message: 'Verified install recipe selected', result: plan });
  return job.id;
}

/**
 * Plays an action of the engine screen and answers with its job id; `null` for an action that is
 * not an engine action, which the fixture handles as it always did.
 */
export function playEngineAction(host: EngineHost, action: ProductAction): string | null {
  switch (action.action) {
    case 'find_install_plan':
      return findPlan(host, action.backend, action.variant);
    case 'install_runtime': {
      // The install is the one engine action a scenario can refuse; the core refuses it before the job.
      const refused = host.refusal();
      return refused === null ? install(host, action.plan, action.runtime) : fail(host, 'install_runtime', refused);
    }
    case 'adopt_runtime':
      return adopt(host, action.registration);
    case 'rollback_runtime':
      return rollback(host, action.id);
    case 'remove_runtime':
      return remove(host, action.id, action.delete_files);
    default:
      return null;
  }
}
