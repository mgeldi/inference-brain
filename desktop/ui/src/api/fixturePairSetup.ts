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
// A cancel is honoured at once: the part that runs is cancelled, the rest wait, and the job ends cancelled.
import type { JobId, JobSnapshot, Pair, ProductSnapshot, RuntimeRegistration } from './types';
import type { PairSetupRequest, PairsApi, PartState, SetupProgress } from './pairs';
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

/** One chain: the pair it sets up, the progress it shows and the job that carries it. */
class Chain {
  private readonly host: PairSetupHost;
  private readonly mode: PairSetupScenario;
  private readonly pair: Pair;
  private readonly request: PairSetupRequest;
  private readonly attempt: number;
  private setup: SetupProgress;
  private job: JobId = '';

  constructor(host: PairSetupHost, mode: PairSetupScenario, pair: Pair, request: PairSetupRequest, attempt: number) {
    this.host = host;
    this.mode = mode;
    this.pair = pair;
    this.request = request;
    this.attempt = attempt;
    this.setup = begin(pair.id, pair.label);
  }

  /** Makes the job and starts the engine part; answers the job's id. */
  start(): JobId {
    const made = this.host.newDriver(`Set up ${this.pair.label} with ${this.pair.backend}`);
    this.job = made.id;
    this.show({ stage: 'preflight', message: 'Preparing the setup' });
    this.engine();
    return made.id;
  }

  private alive(): boolean {
    return this.host.jobStatus(this.job) === 'running';
  }

  /** Shows `setup` with `more` of the job. */
  private show(more: Partial<JobSnapshot> = {}, setup: Partial<SetupProgress> = {}): void {
    this.setup = { ...this.setup, ...setup };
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
      this.after(START_MS, () => { this.model(); });
      return;
    }
    this.show({ stage: 'downloading' }, this.part('engine', { state: 'running' }));
    this.installTick(0);
  }

  private installTick(tick: number): void {
    this.after(ENGINE_TICK_MS, () => {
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
    this.show({ stage: 'downloading', message: 'Downloading' }, this.part('model', { state: 'running' }));
    this.downloadTick(0);
  }

  private downloadTick(tick: number): void {
    const total = this.pair.size_bytes ?? 0;
    this.after(MODEL_TICK_MS, () => {
      const step = tick + 1;
      const downloaded = Math.round((total * step) / MODEL_TICKS);
      if (this.mode === 'fail-download' && this.attempt === 0 && step === FAIL_AT_TICK) {
        this.show(
          { status: 'failed', stage: 'downloading', downloaded_bytes: downloaded, total_bytes: total, progress: step / MODEL_TICKS, message: HUB_503, error: HUB_503 },
          this.part('model', { state: 'failed', because: 'download' }),
        );
        return;
      }
      this.show({ stage: 'downloading', downloaded_bytes: downloaded, total_bytes: total, progress: step / MODEL_TICKS, message: 'Downloading' });
      if (step < MODEL_TICKS) this.downloadTick(step);
      else this.verify(total);
    });
  }

  /** The whole file is there and is being checked; a cancel now scraps all of it. */
  private verify(total: number): void {
    this.show({ stage: 'verifying', downloaded_bytes: total, total_bytes: total, progress: 1, message: 'Checking the file' });
    this.after(VERIFY_MS, () => {
      this.added();
    });
  }

  private added(): void {
    const { pair, request } = this;
    const path = `~/.local/share/inference-brain/models/${pair.repo}/${pair.file}`;
    const runtime = this.host.product().runtimes.find((registered) => registered.backend === pair.backend);
    const row = addDownloaded(
      this.host.wizard,
      { key: pair.id, display_name: pair.label, backend: pair.backend, runtime_id: runtime?.id ?? pair.backend, context: request.context, fields: {} },
      pair.repo,
      path,
    );
    this.show({ stage: 'complete', progress: null, downloaded_bytes: 0, total_bytes: null, message: 'Downloaded and added' }, this.part('model', { state: 'done' }, { model_key: row.key }));
    this.after(START_MS, () => { this.start_(row.key); });
  }

  // --- the start --------------------------------------------------------------------------------------------

  private start_(key: string): void {
    if (this.mode === 'another-model') {
      this.show({ status: 'succeeded', stage: 'complete', progress: 1, message: 'Set up; another model runs', result: { pair: this.pair.id, model_key: key, started: false } }, this.part('start', { state: 'skipped', because: 'another_model_runs' }));
      return;
    }
    this.show({ stage: 'preflight', message: 'Starting' }, this.part('start', { state: 'running' }));
    this.after(START_MS, () => {
      if (this.mode === 'fail-start-memory') {
        this.show({ status: 'failed', stage: 'complete', message: MEMORY_REFUSAL.error, error: MEMORY_REFUSAL.error }, this.part('start', { state: 'failed', because: 'memory_check' }));
        return;
      }
      this.host.startModel(key);
      const more = this.mode === 'vision-failed' ? { vision_failed: VISION_FAILED } : this.mode === 'both-failed' ? { vision_failed: VISION_FAILED, optional_failed: OPTIONAL_FAILED } : {};
      this.show({ status: 'succeeded', stage: 'complete', progress: 1, message: `${this.pair.label} is set up and was asked to start`, result: { pair: this.pair.id, model_key: key, started: true } }, this.part('start', { state: 'done' }, more));
    });
  }

  /** The cancel of the driver: the part that runs is cancelled, and the job ends cancelled. */
  cancel(): void {
    const now = this.setup.now === 'unknown' ? 'engine' : this.setup.now;
    const state = this.setup[now];
    const part = state.state === 'running' || state.state === 'waiting' ? this.part(now, { state: 'cancelled' }) : {};
    this.host.patchJob(this.job, { status: 'cancelled', stage: 'complete', message: 'operation cancelled', setup: { ...this.setup, ...part } });
  }
}

/** The one-button setup of the fixture: the slice `IbApi.pairs` is, and the cancel of its jobs. */
export class PairSetupFixture {
  private attempts = 0;
  private readonly chains = new Map<JobId, Chain>();
  private readonly mode: PairSetupScenario;
  private readonly host: PairSetupHost;
  private readonly refusal: () => string | null;

  constructor(mode: PairSetupScenario, host: PairSetupHost, refusal: () => string | null) {
    this.mode = mode;
    this.host = host;
    this.refusal = refusal;
  }

  /** `IbApi.pairs`, or nothing for a build that has no one-button setup. */
  get slice(): PairsApi | undefined {
    return this.mode === 'off' ? undefined : { setUp: (request) => this.setUp(request) };
  }

  private setUp(request: PairSetupRequest): Promise<JobId> {
    const scripted = this.refusal();
    if (scripted !== null) return Promise.reject(new IbError('refused', scripted));
    const product = this.host.product();
    if (product.jobs.some((job) => job.setup !== null && (job.status === 'running' || job.status === 'queued'))) {
      return Promise.reject(new IbError('refused', 'the window may not ask for setup_pair: a setup is already running'));
    }
    const pair = allPairs(product).find((candidate) => candidate.id === request.id);
    if (pair === undefined) return Promise.reject(new IbError('refused', `\`${request.id}\` is not a model and engine pair on this PC's list`));
    const chain = new Chain(this.host, this.mode, pair, request, this.attempts);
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
