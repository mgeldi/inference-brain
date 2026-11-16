// What the fixture does for the one-button setup of a recommended pair (`pairs.ts`): a chain
// of three parts that plays out on timers the way the shell's chain does, as one driver job whose
// `setup` progress the product snapshot carries. FIXTURE-ONLY: nothing here is in the production bundle.
// The chain is scripted by the address, `?pairsetup=`:
//
//   ok                 (default) the engine installs in 1.5 s, the model downloads in 4 s in eight steps with bytes,
//                      the start takes half a second, then the catalog has the row and the dashboard goes loading, ready
//   fail-download      the model download fails at 40 % with the hub's words; a second press succeeds
//   fail-start-memory  the start is turned down by the memory check, with the daemon's words
//   another-model      a model other than this one runs, so the start is skipped and the chain still ends well
//   installed          the engine is already registered, so its part is skipped
//   old-catalog        the catalog is of the older format: the model part stops before anything is downloaded
//   vision-failed      the setup ends well, and the picture reader could not be fetched (`vision_failed`)
//   both-failed        the setup ends well, and neither the draft layers (`optional_failed`) nor the picture reader could be fetched
//   off                a build with no one-button setup at all (`IbApi.pairs` is absent)
//
// The same chain also sets up a model folder of the Hugging Face tab (`setUpFolder`): a `FolderScript` the
// hub fixture makes (`fixtureHuggingFace.ts`) says what the plan step refuses, how fast the chain runs and
// whether it holds, and the chain plays it. The job has no `setup` while the plan reads the folder's file list.
//
// A cancel is honoured at once: the part that runs is cancelled, the rest wait, and the job ends cancelled.
import type { JobId, JobSnapshot, Pair, ProductSnapshot, RuntimeRegistration } from './types';
import type { FolderSetupRequest, PairSetupRequest, PairsApi, PartState, SetupProgress } from './pairs';
import { IbError } from './api';
import { PINNED } from './fixtureEngines';
import { addDownloaded, type WizardHost } from './fixtureWizard';

export const PAIR_SETUP_SCENARIOS = ['ok', 'fail-download', 'fail-start-memory', 'another-model', 'installed', 'old-catalog', 'vision-failed', 'both-failed', 'off'] as const;
export type PairSetupScenario = (typeof PAIR_SETUP_SCENARIOS)[number];

/** The scenario the address asks for with `?pairsetup=`; a missing or unknown value is `ok`. */
export function pairSetupScenario(search: string): PairSetupScenario {
  const asked = new URLSearchParams(search).get('pairsetup');
  return PAIR_SETUP_SCENARIOS.find((name) => name === asked) ?? 'ok';
}

/** The pace of the chain, from the design: the engine, the model in eight steps, the start. */
export const ENGINE_TICK_MS = 500;
export const MODEL_TICK_MS = 500;
export const START_MS = 500;
/** The file is checked after the last byte: the stage in which a cancel still scraps the whole file. */
export const VERIFY_MS = 1500;
/** The plan step of a folder's setup: the shell reads the file list before the chain begins. */
export const PLAN_MS = 1200;

/** How fast a chain runs, and where it stops for good (`holdAt`, a step of the model's download; `null`: it ends). */
export interface Pace {
  readonly plan: number;
  readonly engine: number;
  readonly model: number;
  readonly start: number;
  readonly verify: number;
  readonly holdAt: number | null;
}

const DEFAULT_PACE: Pace = { plan: PLAN_MS, engine: ENGINE_TICK_MS, model: MODEL_TICK_MS, start: START_MS, verify: VERIFY_MS, holdAt: null };

/** What a chain sets up: a pair of the recommendation, or a model folder of the hub (`file` empty). */
export interface ChainSubject {
  readonly id: string;
  readonly label: string;
  readonly backend: string;
  readonly repo: string;
  readonly file: string;
  readonly size_bytes: number | null;
}

/**
 * How the chain of a model folder goes, as the hub fixture scripts it: what the plan step refuses (the
 * job then fails with that `result`, `error_code` among it, before any part has begun), whether the
 * engine is built on this PC (no bytes) or downloaded, where the folder lands, the pace, and the scenario of
 * the chain's parts.
 */
export interface FolderScript {
  readonly refusal: { readonly words: string; readonly result: Readonly<Record<string, unknown>> } | null;
  /** The engine is compiled on this PC (Linux): the stage, no bytes; on Windows it is a download. */
  readonly build: boolean;
  /** Where the folder lands, as the daemon states a path of this system (`C:\\Users\\…` on Windows, `~/…` on Linux). */
  readonly artifact: string;
  /** What a download that fails says (`fail-download`), where the daemon names a path of this system; the hub's 503 when absent. */
  readonly failWords?: string;
  readonly pace: Pace;
  readonly mode: PairSetupScenario;
  readonly context: number;
}

/** The setup of a folder as the hub fixture makes it from a request: the subject the chain sets up and its script, or the words of a refusal of the command. */
export type FolderSetup = { readonly subject: ChainSubject; readonly script: FolderScript } | string;
const ENGINE_TICKS = 3;
const MODEL_TICKS = 8;
/** The step of the download at which `fail-download` fails: 40 % of the bytes. */
const FAIL_AT_TICK = 3;
/** The size the fixture says an engine archive is. */
const ENGINE_BYTES = 31_457_280;

const HUB_503 = 'huggingface.co answered 503 (Service Unavailable)';
const OLD_CATALOG = 'the catalog is a schema 1 file, which holds no profile';
const VISION_FAILED = 'the picture reader mmproj-Swift-Qwen3.8-Flash-Next-BF16.gguf failed its checksum';
const OPTIONAL_FAILED = 'the draft layers could not be fetched: huggingface.co answered 503 (Service Unavailable)';
const MEMORY_REFUSAL = {
  ok: false,
  error: 'The model cannot fit: its weights alone need more memory than this PC has free',
  error_code: 'preflight_blocked',
  preflight_facts: { model: 'tiny' },
} as const;

/** What the chain reads and changes of the fixture. */
export interface PairSetupHost {
  product(): ProductSnapshot;
  /** The wizard's host: the row the download adds (`addDownloaded`). */
  readonly wizard: WizardHost;
  /** Replaces the runtimes and tells the window; a runtime makes the catalog, as the first install does. */
  setRuntimes(runtimes: readonly RuntimeRegistration[]): void;
  /** Makes the driver job, newest first, running. */
  newDriver(label: string): JobSnapshot;
  patchJob(id: string, patch: Partial<JobSnapshot>): void;
  jobStatus(id: string): JobSnapshot['status'] | null;
  later(milliseconds: number, work: () => void): void;
  /** The start: the dashboard goes loading and then ready, as a start of the window does. */
  startModel(key: string): void;
}

// The library's setup takes any pair of its candidates (the fit is not judged again): the ones that fit
// nowhere (`too_big`) among them, which the way an engine is chosen by hand sets up after a confirmation.
const allPairs = (product: ProductSnapshot): readonly Pair[] =>
  product.pairs.lists.flatMap((list) => [...(list.top === null ? [] : [list.top]), ...list.alternatives, ...list.manual, ...(list.too_big ?? [])]);

const begin = (pair: string, label: string): SetupProgress => ({
  pair,
  label,
  now: 'engine',
  engine: { state: 'waiting' },
  model: { state: 'waiting' },
  start: { state: 'waiting' },
  model_key: null,
  engine_version: null,
  optional_failed: null,
  vision_failed: null,
});

function registration(backend: string, version: string): RuntimeRegistration {
  const id = `${backend}-${version}`;
  return {
    id,
    backend,
    label: backend === 'llama-cpp' ? 'llama.cpp' : backend,
    version,
    program: `~/.local/share/inference-brain/runtimes/${id}/bin/server`,
    runtime_dir: `~/.local/share/inference-brain/runtimes/${id}`,
    ownership: 'managed',
    source: `archive:${backend}/${version}`,
    integrity: `sha256:${'0'.repeat(64)}`,
    previous: [],
  };
}

/** One chain: what it sets up, the progress it shows and the job that carries it. */
class Chain {
  private readonly host: PairSetupHost;
  private readonly mode: PairSetupScenario;
  private readonly pair: ChainSubject;
  private readonly context: number;
  private readonly attempt: number;
  private readonly script: FolderScript | null;
  private readonly pace: Pace;
  private setup: SetupProgress;
  /** The job carries the progress: `show` has been called (the plan step of a folder has none). */
  private shown = false;
  private job: JobId = '';

  constructor(host: PairSetupHost, mode: PairSetupScenario, pair: ChainSubject, context: number, attempt: number, script: FolderScript | null = null) {
    this.host = host;
    this.mode = mode;
    this.pair = pair;
    this.context = context;
    this.attempt = attempt;
    this.script = script;
    this.pace = script?.pace ?? DEFAULT_PACE;
    this.setup = begin(pair.id, pair.label);
  }

  /** Makes the job and starts the engine part (a folder's chain reads the file list first); answers the job's id. */
  start(): JobId {
    const { script } = this;
    const made = this.host.newDriver(script === null ? `Set up ${this.pair.label} with ${this.pair.backend}` : `Set up ${this.pair.repo} with ${this.pair.backend}`);
    this.job = made.id;
    if (script === null) {
      this.show({ stage: 'preflight', message: 'Preparing the setup' });
      this.engine();
      return made.id;
    }
    // The plan step: no progress of the chain yet, nothing written; a refusal ends the job here.
    this.host.patchJob(this.job, { stage: 'preflight', message: 'Reading the folder\'s file list' });
    this.after(this.pace.plan, () => {
      if (script.refusal === null) {
        this.show({ stage: 'preflight', message: 'Preparing the setup' });
        this.engine();
        return;
      }
      this.host.patchJob(this.job, { status: 'failed', stage: 'preflight', message: script.refusal.words, error: script.refusal.words, result: script.refusal.result });
    });
    return made.id;
  }

  private alive(): boolean {
    return this.host.jobStatus(this.job) === 'running';
  }

  /** Shows `setup` with `more` of the job. */
  private show(more: Partial<JobSnapshot> = {}, setup: Partial<SetupProgress> = {}): void {
    this.setup = { ...this.setup, ...setup };
    this.shown = true;
    this.host.patchJob(this.job, { setup: this.setup, ...more });
  }

  private part(part: 'engine' | 'model' | 'start', state: PartState, more: Partial<SetupProgress> = {}): Partial<SetupProgress> {
    return { now: part, [part]: state, ...more };
  }

  /** Runs `work` after `milliseconds` if the job still runs; a cancel has ended the chain by then. */
  private after(milliseconds: number, work: () => void): void {
    this.host.later(milliseconds, () => {
      if (this.alive()) work();
    });
  }

  // --- the engine ---------------------------------------------------------------------------------------

  private engine(): void {
    if (this.mode === 'installed' && !this.host.product().runtimes.some((runtime) => runtime.backend === this.pair.backend)) {
      // this scenario is a PC that has the engine: it is there before the chain looks
      this.host.setRuntimes([...this.host.product().runtimes, registration(this.pair.backend, PINNED[this.pair.backend] ?? '0.0.0')]);
    }
    const installed = this.host.product().runtimes.find((runtime) => runtime.backend === this.pair.backend);
    const present = this.host.product().catalog_state.state === 'present';
    if (installed !== undefined && present) {
      this.show({}, this.part('engine', { state: 'skipped', because: 'already_installed' }, { engine_version: installed.version }));
      this.after(this.pace.start, () => { this.model(); });
      return;
    }
    this.show({ stage: this.script?.build === true ? 'building' : 'downloading' }, this.part('engine', { state: 'running' }));
    this.installTick(0);
  }

  private installTick(tick: number): void {
    this.after(this.pace.engine, () => {
      if (tick + 1 < ENGINE_TICKS && this.script?.build === true) {
        // a tool compiles the engine on this PC: the stage, no bytes
        this.show({ stage: 'building', message: 'building' });
        this.installTick(tick + 1);
        return;
      }
      if (tick + 1 < ENGINE_TICKS) {
        const stages = ['downloading', 'verifying', 'installing'] as const;
        const stage = stages[tick + 1] ?? 'installing';
        const downloaded = Math.round((ENGINE_BYTES * (tick + 1)) / ENGINE_TICKS);
        this.show({ stage, downloaded_bytes: downloaded, total_bytes: ENGINE_BYTES, progress: (tick + 1) / ENGINE_TICKS, message: stage });
        this.installTick(tick + 1);
        return;
      }
      const version = PINNED[this.pair.backend] ?? '0.0.0';
      const current = this.host.product().runtimes.filter((runtime) => runtime.backend !== this.pair.backend);
      this.host.setRuntimes([...current, registration(this.pair.backend, version)]);
      this.show({ stage: 'preflight', downloaded_bytes: 0, total_bytes: null, progress: null, message: 'Engine installed' }, this.part('engine', { state: 'done' }, { engine_version: version }));
      this.model();
    });
  }

  // --- the model --------------------------------------------------------------------------------------------

  private model(): void {
    if (this.mode === 'old-catalog') {
      this.show({ status: 'failed', stage: 'complete', message: OLD_CATALOG, error: OLD_CATALOG }, this.part('model', { state: 'failed', because: 'old_catalog' }));
      return;
    }
    // Every file of the folder is whole in the models folder already: nothing is downloaded, the row is added.
    if (this.script !== null && (this.pair.size_bytes ?? 0) === 0) {
      this.added(true);
      return;
    }
    this.show({ stage: 'downloading', message: 'Downloading' }, this.part('model', { state: 'running' }));
    this.downloadTick(0);
  }

  private downloadTick(tick: number): void {
    const total = this.pair.size_bytes ?? 0;
    this.after(this.pace.model, () => {
      const step = tick + 1;
      const downloaded = Math.round((total * step) / MODEL_TICKS);
      if (this.mode === 'fail-download' && this.attempt === 0 && step === FAIL_AT_TICK) {
        const words = this.script?.failWords ?? HUB_503;
        this.show(
          { status: 'failed', stage: 'downloading', downloaded_bytes: downloaded, total_bytes: total, progress: step / MODEL_TICKS, message: words, error: words },
          this.part('model', { state: 'failed', because: 'download' }),
        );
        return;
      }
      this.show({ stage: 'downloading', downloaded_bytes: downloaded, total_bytes: total, progress: step / MODEL_TICKS, message: 'Downloading' });
      if (step === this.pace.holdAt) return;
      if (step < MODEL_TICKS) this.downloadTick(step);
      else this.verify(total);
    });
  }

  /** The whole file is there and is being checked; a cancel now scraps all of it. */
  private verify(total: number): void {
    this.show({ stage: 'verifying', downloaded_bytes: total, total_bytes: total, progress: 1, message: 'Checking the file' });
    this.after(this.pace.verify, () => {
      this.added();
    });
  }

  private added(here = false): void {
    const { pair } = this;
    const path = this.script?.artifact ?? `~/.local/share/inference-brain/models/${pair.repo}${pair.file === '' ? '' : `/${pair.file}`}`;
    const runtime = this.host.product().runtimes.find((registered) => registered.backend === pair.backend);
    const row = addDownloaded(
      this.host.wizard,
      { key: pair.id, display_name: pair.label, backend: pair.backend, runtime_id: runtime?.id ?? pair.backend, context: this.context, fields: {} },
      pair.repo,
      path,
    );
    this.show({ stage: 'complete', progress: null, downloaded_bytes: 0, total_bytes: null, message: 'Downloaded and added' }, this.part('model', here ? { state: 'skipped', because: 'already_here' } : { state: 'done' }, { model_key: row.key }));
    this.after(this.pace.start, () => { this.start_(row.key); });
  }

  // --- the start --------------------------------------------------------------------------------------------

  private start_(key: string): void {
    if (this.mode === 'another-model') {
      this.show({ status: 'succeeded', stage: 'complete', progress: 1, message: 'Set up; another model runs', result: { pair: this.pair.id, model_key: key, started: false } }, this.part('start', { state: 'skipped', because: 'another_model_runs' }));
      return;
    }
    this.show({ stage: 'preflight', message: 'Starting' }, this.part('start', { state: 'running' }));
    this.after(this.pace.start, () => {
      if (this.mode === 'fail-start-memory') {
        this.show({ status: 'failed', stage: 'complete', message: MEMORY_REFUSAL.error, error: MEMORY_REFUSAL.error }, this.part('start', { state: 'failed', because: 'memory_check' }));
        return;
      }
      this.host.startModel(key);
      const more = this.mode === 'vision-failed' ? { vision_failed: VISION_FAILED } : this.mode === 'both-failed' ? { vision_failed: VISION_FAILED, optional_failed: OPTIONAL_FAILED } : {};
      this.show({ status: 'succeeded', stage: 'complete', progress: 1, message: `${this.pair.label} is set up and was asked to start`, result: { pair: this.pair.id, model_key: key, started: true } }, this.part('start', { state: 'done' }, more));
    });
  }

  /**
   * The cancel of the driver: the part that runs is cancelled, and the job ends cancelled where it stood, as the
   * service's does: its stage stays the last one, and a plan step that had no progress yet ends with none.
   */
  cancel(): void {
    const now = this.setup.now === 'unknown' ? 'engine' : this.setup.now;
    const state = this.setup[now];
    const part = state.state === 'running' || state.state === 'waiting' ? this.part(now, { state: 'cancelled' }) : {};
    this.host.patchJob(this.job, { status: 'cancelled', message: 'operation cancelled', ...(this.shown ? { setup: { ...this.setup, ...part } } : {}) });
  }
}

/** The one-button setup of the fixture: the slice `IbApi.pairs` is, and the cancel of its jobs. */
export class PairSetupFixture {
  private attempts = 0;
  private readonly chains = new Map<JobId, Chain>();
  private readonly mode: PairSetupScenario;
  private readonly host: PairSetupHost;
  private readonly refusal: () => string | null;
  private readonly folder: (request: FolderSetupRequest) => FolderSetup;

  constructor(mode: PairSetupScenario, host: PairSetupHost, refusal: () => string | null, folder: (request: FolderSetupRequest) => FolderSetup) {
    this.mode = mode;
    this.host = host;
    this.refusal = refusal;
    this.folder = folder;
  }

  /** `IbApi.pairs`, or nothing for a build that has no one-button setup. */
  get slice(): PairsApi | undefined {
    return this.mode === 'off' ? undefined : { setUp: (request) => this.setUp(request), setUpFolder: (request) => this.setUpFolder(request) };
  }

  /** The refusal the shell gives before it makes a job: a scripted one, or a setup that already runs. */
  private refused(command: string): IbError | null {
    const scripted = this.refusal();
    if (scripted !== null) return new IbError('refused', scripted);
    const running = this.host.product().jobs.some((job) => job.setup !== null && (job.status === 'running' || job.status === 'queued'));
    return running ? new IbError('refused', `the window may not ask for ${command}: a setup is already running`) : null;
  }

  private setUp(request: PairSetupRequest): Promise<JobId> {
    const refused = this.refused('setup_pair');
    if (refused !== null) return Promise.reject(refused);
    const pair = allPairs(this.host.product()).find((candidate) => candidate.id === request.id);
    if (pair === undefined) return Promise.reject(new IbError('refused', `\`${request.id}\` is not a model and engine pair on this PC's list`));
    return this.run(new Chain(this.host, this.mode, pair, request.context, this.attempts));
  }

  /** The setup of a model folder of the hub: the chain of the script the hub fixture made for the request. */
  private setUpFolder(request: FolderSetupRequest): Promise<JobId> {
    const refused = this.refused('setup_model_folder');
    if (refused !== null) return Promise.reject(refused);
    const found = this.folder(request);
    if (typeof found === 'string') return Promise.reject(new IbError('refused', found));
    return this.run(new Chain(this.host, found.script.mode, found.subject, found.script.context, this.attempts, found.script));
  }

  private run(chain: Chain): Promise<JobId> {
    this.attempts += 1;
    const id = chain.start();
    this.chains.set(id, chain);
    return Promise.resolve(id);
  }

  /** Cancels the chain behind `id`; whether it was one. */
  cancel(id: JobId): boolean {
    const chain = this.chains.get(id);
    if (chain === undefined) return false;
    this.chains.delete(id);
    chain.cancel();
    return true;
  }
}
