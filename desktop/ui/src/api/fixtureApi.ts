// `IbApi` without a daemon: the answers come from a scenario file, shifted to the present, and a
// few actions play out on timers the way the daemon would. A page of the fixture build is what the
// Playwright specs and the visual comparison run against. Fixture-only: nothing here is in the
// production bundle (the dist audit looks for FIXTURE_SENTINEL).
import { IbError, type IbApi } from './api';
import { AGENT_LEDGER, AGENT_LEDGER_AGO_MS, AGENT_STEP_MS, activityFixture, activityOptions, agentRequests, imageEvents, noisyHourHistory, requestsFixture, startEvents } from './fixtureActivity';
import { EnergyFixture, energyOptions } from './fixtureEnergy';
import { engineFacts, installedStrata, locateRuntime, offersMode, ownStrata, playEngineAction, withConfigured, withPlatform, type EngineHost } from './fixtureEngines';
import { playMoveModels, shadowedRows, type MoveHost } from './fixtureMoveModels';
import { strataPcOf } from './fixtureStrataInstall';
import { applyAction } from './fixtureActions';
import { withDefaultSettings, withSavedDefaults } from './fixtureDefaults';
import { FixtureKeyring, keyringMode } from './fixtureCredentials';
import { installFixtureChrome, mountSwitcher } from './fixtureChrome';
import { OPEN_CRASH_FOLDER_CALL, crashSummaryOf } from './fixtureCrash';
import type { CrashSummary } from './crash';
import { AppUpdateFixture } from './fixtureAppUpdate';
import type { EngineFacts } from './engines';
import { HubFixture, type HubHost } from './fixtureHuggingFace';
import { expertOptions, expertPreview, expertSlice, factsOf, savedArgsOf, withExpertCatalog } from './fixtureExpert';
import { fixtureCosts } from './fixtureCosts';
import type { CostCandidate, CostsApi } from './costs';
import { withLogin } from './fixtureLogin';
import { withEngineRow } from './fixtureEngine';
import { withReachRow } from './fixtureReach';
import { withStrataRow } from './fixtureStrata';
import { VisionFixture, type VisionHost } from './fixtureVision';
import type { StagedReader } from './vision';
import { completed } from './dashboardList';
import { DashboardEventSchema } from './schemas';
import { loadScenario, retarget, shiftEpoch, type Scenario, type ScenarioSource } from './fixtureData';
import { engineMovedDashboard, modelPreview, renamedDashboard, restartedDashboard } from './fixtureModelDetail';
import { NO_FALLBACK_WORDS, SHUTDOWN_RESULT, fallbackKey } from './fixtureService';
import { judgeStart, preflightMode, withOtherApps, type FixtureSwitchReply } from './fixturePreflight';
import { ProbeFixture, probeStart, type ProbeHost } from './fixtureProbe';
import { PairSetupFixture, pairSetupScenario, type PairSetupHost } from './fixturePairSetup';
import type { PairsApi } from './pairs';
import { withPairs } from './fixturePairs';
import { addDownloaded, playWizardAction, recipesSlice, setupOptions, setupSlice, unloadedPreview, withAdded, type WizardHost } from './fixtureWizard';
import { playArchiveAction, markDownloaded as markArchivedDownloaded, type ArchiveHost } from './fixtureArchive';
import { playRemovalAction, withoutRemoved, type RemovalHost } from './fixtureModelRemoval';
import { fixtureUsage, playRoleAction, tableOf, withRoles, type RoleHost, type RoleTable } from './fixtureRoles';
import { playSettingsAction, type SettingsHost } from './fixtureSettings';
import { SWITCH_MS, parseFixtureOptions, type FixtureOptions, type ScenarioName } from './fixtureOptions';
import type { KnobEdit, ProfilePreview } from './preview';
import type {
  ConnectionState,
  ControlAction,
  CredentialsView,
  Dashboard,
  DashboardUpdate,
  GatewayInfo,
  IbEvent,
  JobId,
  JobSnapshot,
  ModelRow,
  ProductAction,
  ProductSnapshot,
  TelemetryHistory,
  TelemetryRequests,
  UiPrefs,
} from './types';

/** The token the fixture shows. Shaped like a canary, never like a real key. */
export const FIXTURE_TOKEN = 'ib_test_0123456789abcdef0123456789abcdef';

const GONE = 'The daemon does not answer.';

/** How long a canned sample answer takes: the scenario's engine reports no speed, so it is slower. */
const SAMPLE_MS = 380;
const SAMPLE_SLOW_MS = 520;
/** How long a daemon that is started again needs before it answers. */
const START_AGAIN_MS = 700;

/** What a sample answers: a model replies in the language it is asked in. */
const SAMPLE_REPLY = {
  en: 'The local connection is up and answering.',
  de: 'Die lokale Verbindung steht und antwortet.',
  xx: 'The local connection is up and answering.',
} as const;

/**
 * How the next mutation is refused, scripted by a spec: the daemon's own 409 or 503 reaches the
 * window either as the command's rejection or as the failed job that follows an accepted command.
 */
export interface Refusal {
  readonly words: string;
  readonly how: 'rejection' | 'job';
  /** The word the shell sends beside a rejection (`kind` of its error, e.g. `catalog_foreign`); a job has none. */
  readonly shell?: string;
  /** The structured body the daemon wrote beside the words (the memory preflight's `409`): the failed job's `result`. */
  readonly result?: unknown;
}

/** What a spec or a test can reach next to the `IbApi`. */
export interface FixtureHandle {
  readonly options: FixtureOptions;
  readonly scenario: ScenarioName;
  /** The calls that have no visible effect in the fixture, in order (`shell.hide`, `token.copy`, ...). */
  readonly calls: readonly string[];
  /** Plays another scenario as if the daemon had changed: connection, dashboard and product events. */
  setScenario(name: ScenarioName): Promise<void>;
  /** Makes the shell say something no scenario does (a notice, a lost connection, a quit): what a spec needs. */
  push(event: IbEvent): void;
  /** The next start, wake, stop, restart, sample, saved setting, daemon start or lease take-back is refused in these words. */
  refuseNext(refusal: Refusal | null): void;
  /** `refuseNext` as a failed job: the shorthand of a spec that only needs the daemon's words to reach the window. */
  failNext(message: string): void;
  /** What the folder picker answers from now on: a path, or `null` for a cancelled dialog. */
  answerFolder(path: string | null): void;
  /** Cancels the timers. */
  dispose(): void;
}

export interface FixtureApi extends IbApi {
  readonly fixture: FixtureHandle;
}

function prefsOf(options: FixtureOptions): UiPrefs {
  return {
    language: options.lang === 'xx' ? 'en' : options.lang,
    theme: options.theme ?? 'system',
    contrast: 'normal',
    mode: options.mode,
    models_view: options.view,
    // The word of a new install: the shell's own default (`ModelsSort::default` of `src/desktop/prefs.rs`).
    models_sort: 'recommended',
    ui_size: options.size,
    reduced_motion: false,
    wizard_done: options.scenario !== 'empty',
    // the price is the daemon's tariff now (`fixtureEnergy.ts`); the older preferences hold none
    energy_price: null,
    energy_currency: 'EUR',
  };
}

class Fixture implements FixtureApi, FixtureHandle {
  private current: Scenario;
  private currentName: ScenarioName;
  private dashboardNow: Dashboard | null;
  private connection: ConnectionState;
  /** The product as the scenario and the actions left it; `product` adds the recommendation the library would make for it (`fixturePairs.ts`). */
  private productBase: ProductSnapshot;
  private prefsNow: UiPrefs;
  private offers = false;
  /** The role table the actions edited; `null` serves the scenario's own. */
  private roles: RoleTable | null = null;
  /** The rows the setup registered; the served list holds them whatever scenario plays. */
  private added: readonly ModelRow[] = [];
  /** The keys the actions took out of the catalog; the served list does not hold them whatever scenario plays. */
  private removed: ReadonlySet<string> = new Set();
  private jobs = 0;
  /** The invented Hugging Face hub (`fixtureHuggingFace.ts`): searches, downloads, the token it was given. */
  private readonly hub = new HubFixture();
  /** The images switch of every row and the action behind it (`fixtureVision.ts`). */
  private readonly vision = new VisionFixture();
  private refusal: Refusal | null = null;
  private folder: string | null = '~/Documents';
  private readonly listeners = new Set<(event: IbEvent) => void>();
  private readonly timers = new Set<ReturnType<typeof setTimeout>>();
  /** The page's query string: the fixture-only switches of the screens that have them. */
  private readonly search = typeof window === 'undefined' ? '' : window.location.search;
  private readonly expertOptions = expertOptions(this.search);
  /** `?preflight=block|warn`: the memory check of the fixture daemon (`fixturePreflight.ts`). */
  private readonly preflight = preflightMode(this.search);
  /** `?facts=configured&ownstrata=N`: a configured PC whose own Strata is at a version of its own, with N models on it. */
  private readonly ownStrata = ownStrata(this.search);
  /** `?facts=configured&installed=strata`: the tested Strata Inference Brain installed beside the owner's own. */
  private readonly installedStrata = installedStrata(this.search);
  private readonly legacyWsl = new URLSearchParams(this.search).get('legacywsl') === '1';
  private readonly probe: ProbeFixture;
  /** The system keyring (`fixtureCredentials.ts`): which credentials hold a value, never the value. `?keyring=locked` is one that waits for its owner. */
  private readonly keyring = new FixtureKeyring(keyringMode(this.search));
  private readonly recorded: string[] = [];

  private get product(): ProductSnapshot {
    return this.vision.catalog(withPairs(this.productBase, this.search), this.dashboardNow === null ? [] : this.restyled(this.dashboardNow).models.models, this.current.preview?.model ?? null);
  }

  private set product(next: ProductSnapshot) {
    this.productBase = next;
  }

  constructor(
    readonly options: FixtureOptions,
    first: Scenario,
    private readonly source: ScenarioSource,
  ) {
    this.current = first;
    this.currentName = options.scenario;
    this.dashboardNow = first.dashboard;
    this.connection = first.connection;
    this.productBase = withDefaultSettings(withExpertCatalog(withConfigured(withPlatform(withLogin(first.product, options.login), options.platform, this.legacyWsl), options.facts, this.ownStrata, this.installedStrata), first.preview, this.expertOptions), first.dashboard);
    this.probe = new ProbeFixture(probeStart(this.search), first.dashboard?.status.model ?? null);
    this.prefsNow = prefsOf(options);
  }

  // --- the handle -------------------------------------------------------------------------------

  get fixture(): FixtureHandle {
    return this;
  }

  get scenario(): ScenarioName {
    return this.currentName;
  }

  get calls(): readonly string[] {
    return this.recorded;
  }

  // --- events -----------------------------------------------------------------------------------

  subscribe(handler: (event: IbEvent) => void): () => void {
    this.listeners.add(handler);
    // The shell's poller pushes within a second; the fixture says where things stand at once.
    queueMicrotask(() => {
      if (!this.listeners.has(handler)) return;
      for (const event of this.snapshotEvents()) handler(event);
    });
    return () => {
      this.listeners.delete(handler);
    };
  }

  private snapshotEvents(): IbEvent[] {
    const events: IbEvent[] = [{ kind: 'connection', state: this.connection }];
    if (this.dashboardNow !== null) events.push({ kind: 'dashboard', dashboard: this.fresh(this.dashboardNow) });
    events.push({ kind: 'product', snapshot: this.product });
    return events;
  }

  failNext(message: string): void {
    this.refuseNext({ words: message, how: 'job' });
  }

  answerFolder(path: string | null): void {
    this.folder = path;
  }

  push(event: IbEvent): void {
    const heard = event.kind === 'dashboard' ? { kind: 'dashboard' as const, dashboard: this.edge(event.dashboard) } : event;
    // What the shell says is what the next read says too.
    if (heard.kind === 'connection') this.connection = heard.state;
    if (heard.kind === 'product') this.product = heard.snapshot;
    // an event without its list is the held list's document (the shell's command answers the whole one)
    if (heard.kind === 'dashboard') this.dashboardNow = completed(this.dashboardNow, heard.dashboard) ?? this.dashboardNow;
    this.emit(heard);
  }

  /**
   * A dashboard pushed from outside (a spec) as the page would read it from the shell: through the
   * schema of the event, which leaves out what no screen reads. A spec that moves a leaf the real
   * page never parses then moves nothing, as it does in the window; a document the schema refuses is
   * handed on as it is, since the fixture's own are scenario files the schema has read already.
   */
  private edge(dashboard: DashboardUpdate): DashboardUpdate {
    const read = DashboardEventSchema.safeParse(dashboard);
    return read.success ? read.data : dashboard;
  }

  refuseNext(refusal: Refusal | null): void {
    this.refusal = refusal;
  }

  /** The scripted refusal, once: it is spent by the mutation that takes it. */
  private takeRefusal(): Refusal | null {
    const refusal = this.refusal;
    this.refusal = null;
    return refusal;
  }

  /** Throws the scripted refusal when it is a rejection of the command itself. */
  private rejectIfScripted(): Refusal | null {
    const refusal = this.takeRefusal();
    if (refusal?.how === 'rejection') throw new IbError('refused', refusal.words, refusal.shell ?? null);
    return refusal;
  }

  private emit(event: IbEvent): void {
    for (const listener of [...this.listeners]) listener(event);
  }

  private later(milliseconds: number, work: () => void): void {
    const timer = setTimeout(() => {
      this.timers.delete(timer);
      work();
    }, milliseconds);
    this.timers.add(timer);
  }

  /** Resolves after `milliseconds`, on the same timer bookkeeping (a read that answers late). */
  private settles(milliseconds: number): Promise<void> {
    return new Promise((resolve) => {
      this.later(milliseconds, resolve);
    });
  }

  dispose(): void {
    for (const timer of this.timers) clearTimeout(timer);
    this.timers.clear();
    this.listeners.clear();
  }

  // --- reads ------------------------------------------------------------------------------------

  /** `document` with the scenario's model made the Strata row the page asked for (`?engine=strata`), if it did. */
  private restyled(document: Dashboard): Dashboard {
    const model = this.current.preview?.model ?? null;
    return withReachRow(withEngineRow(withStrataRow(document, model, this.expertOptions.strata ?? null), model, this.expertOptions.engine ?? null), model, this.expertOptions.reach ?? null);
  }

  /** `dashboard` moved so that its `sampled_at_ms` is the present, with the roles the actions left. */
  private fresh(document: Dashboard): Dashboard {
    const asked = this.restyled(document);
    const moved = this.vision.rows(withoutRemoved(withAdded(withRoles(shiftEpoch(asked, Date.now() - (asked.sampled_at_ms ?? Date.now())), this.roles), this.added), this.removed), this.current.preview?.model ?? null);
    // `?events=start`: one fresh model start as the daemon's log told it, laid over the scenario's events.
    const model = moved.status.model;
    const events = activityOptions(this.search).events;
    const started = events === 'start' && model !== null
      ? { ...moved, events: { events: [...(moved.events?.events ?? []), ...startEvents(Date.now(), model).events] } }
      : events === 'image' && model !== null
        ? { ...moved, events: { events: [...(moved.events?.events ?? []), ...imageEvents(Date.now(), model).events] } }
        : moved;
    // `?requests=off|agent`: an engine that reports no per-request figures, or the agent traffic of
    // a machine whose context is 99,9 % cache. Both stand on the present, like every time here.
    const withRequests = requestsFixture(started, activityOptions(this.search).requests, Date.now());
    // the ledger's component and the models' rates are the fixture daemon's own, whatever the scenario says
    return this.ledger.decorate(withRequests.context_probe === null ? withRequests : { ...withRequests, context_probe: { ...withRequests.context_probe, ...this.probe.state } });
  }

  dashboard(): Promise<Dashboard> {
    if (this.dashboardNow === null) return Promise.reject(new IbError('gone', GONE));
    return Promise.resolve(this.fresh(this.dashboardNow));
  }

  telemetryHistory(): Promise<TelemetryHistory> {
    const history = this.current.telemetry_history;
    if (history === null) return Promise.reject(new IbError('gone', GONE));
    // `?speed=noisy`: an hour of realistic noisy speed (bursts of 0–230 tok/s, idle gaps) laid on
    // the present, so the Activity zoom, trend and gap behaviour can be seen and screenshotted.
    if (activityOptions(this.search).speed === 'noisy') {
      const holders = this.dashboardNow === null ? [] : this.fresh(this.dashboardNow).status.lease.holders;
      const leaseSince = holders.length === 0 ? null : Math.min(...holders.map((holder) => holder.since_ms));
      return Promise.resolve(noisyHourHistory(Date.now(), leaseSince));
    }
    const last = history.samples.at(-1)?.t_ms;
    const moved = shiftEpoch(history, last === undefined ? 0 : Date.now() - last);
    // The scenario's token counters belong to its own requests, not to the agent's.
    if (activityOptions(this.search).requests !== 'agent') return Promise.resolve(moved);
    return Promise.resolve({ ...moved, samples: moved.samples.map((sample) => ({ ...sample, generated: null })) });
  }

  /**
   * The launch's finished requests, moved to the present like every other time of the fixture, and
   * answered by the page's `?requests=` option: `off` is an engine that reports none, `agent` the
   * traffic of a machine whose context is 99,9 % cache.
   */
  telemetryRequests(): Promise<TelemetryRequests> {
    const history = this.current.request_history;
    if (history === null) return Promise.reject(new IbError('gone', GONE));
    const mode = activityOptions(this.search).requests;
    const last = history.requests.at(-1)?.ended_ms;
    const moved = shiftEpoch(history, last === undefined ? 0 : Date.now() - last);
    if (mode === 'off') return Promise.resolve({ ...moved, kept: 0, requests: [] });
    if (mode === 'agent') {
      const now = Date.now();
      return Promise.resolve({
        generation: moved.generation,
        kept: AGENT_LEDGER,
        requests: agentRequests(now, AGENT_LEDGER, AGENT_LEDGER_AGO_MS, AGENT_STEP_MS),
      });
    }
    return Promise.resolve(moved);
  }

  gateway(): Promise<GatewayInfo> {
    const gateway = this.current.gateway;
    return gateway === null ? Promise.reject(new IbError('gone', GONE)) : Promise.resolve(gateway);
  }

  productSnapshot(): Promise<ProductSnapshot> {
    return Promise.resolve(this.product);
  }

  credentials(): Promise<CredentialsView> {
    this.recorded.push('credentials');
    return Promise.resolve(this.keyring.view(this.product.catalog.models));
  }

  /** The scenario's preview document, for the model asked for and moved by the staged edits (`fixtureModelDetail.ts`). */
  async preview(modelKey: string, edits: readonly KnobEdit[], reader?: StagedReader, unset?: readonly string[]): Promise<ProfilePreview> {
    this.recorded.push(`preview ${modelKey}`);
    const document = await this.previewDocument(modelKey);
    if (document === null) {
      throw new IbError('refused', 'This scenario has no catalog row to preview.');
    }
    const view = this.expertView(document, modelKey, edits, null, reader, unset);
    // A board that names the model and none of its memory (`windows`, WDDM) is served as it reads.
    const board = this.dashboardNow?.gpu;
    const asRead = board?.model_pid != null && board.model_memory_mib == null;
    return this.preflight === 'off' || asRead ? view : withOtherApps(view);
  }

  /** The preview the page shows for `modelKey` with `edits`: the scenario's row on the card as the
   * page has it, the expert knobs it states, and the other programs on the card (`preview()`). */
  private previewOf(modelKey: string, edits: readonly KnobEdit[]): ProfilePreview {
    const document = this.current.preview;
    if (document === null) throw new IbError('refused', 'This scenario has no catalog row to preview.');
    const view = this.expertView(document, modelKey, edits, null);
    return this.preflight === 'off' ? view : withOtherApps(view);
  }

  /** The preview of `modelKey` over the row's raw arguments, or over `args` while they are being typed (`fixtureExpert.ts`). */
  private expertView(document: ProfilePreview, modelKey: string, edits: readonly KnobEdit[], args: readonly string[] | null, reader?: StagedReader, unset?: readonly string[]): ProfilePreview {
    const base = modelPreview(document, { modelKey, edits, product: this.product, dashboard: this.dashboardNow === null ? null : this.fresh(this.dashboardNow), search: this.search, ...(reader === undefined ? {} : { reader }) });
    return expertPreview(base, { modelKey, edits, args: args ?? savedArgsOf(this.product, modelKey), product: this.product, dashboard: this.dashboardNow === null ? null : this.restyled(this.dashboardNow), strata: this.expertOptions.strata, engine: this.expertOptions.engine, reach: this.expertOptions.reach, basis: this.expertOptions.basis, ...(unset === undefined ? {} : { unset }) });
  }

  /** The scenario's own document; a row the setup registered has none there, so it takes the ready scenario's on an empty card. */
  private async previewDocument(modelKey: string): Promise<ProfilePreview | null> {
    if (this.current.preview !== null) return this.current.preview;
    if (!this.added.some((row) => row.key === modelKey)) return null;
    const ready = (await this.source('ready')).preview;
    return ready === null ? null : unloadedPreview(ready);
  }

  // --- scenes -----------------------------------------------------------------------------------

  async setScenario(name: ScenarioName): Promise<void> {
    const next = await this.source(name);
    this.current = next;
    this.currentName = name;
    this.roles = null;
    this.added = [];
    this.removed = new Set();
    this.dashboardNow = next.dashboard;
    this.connection = next.connection;
    this.product = withDefaultSettings(withExpertCatalog(withConfigured(withPlatform(withLogin(next.product, this.options.login), this.options.platform, this.legacyWsl), this.options.facts, this.ownStrata, this.installedStrata), next.preview, this.expertOptions), next.dashboard);
    for (const event of this.snapshotEvents()) this.emit(event);
  }

  private showDashboard(dashboard: Dashboard): void {
    this.dashboardNow = dashboard;
    this.emit({ kind: 'dashboard', dashboard: this.fresh(dashboard) });
  }

  // --- jobs -------------------------------------------------------------------------------------

  private newJob(label: string, status: JobSnapshot['status'], outcome: { result?: unknown; error?: string } = {}): JobSnapshot {
    this.jobs += 1;
    const id = `fixture-job-${String(this.jobs)}`;
    const done = status === 'succeeded' || status === 'failed';
    const job: JobSnapshot = {
      id,
      label,
      stage: done ? 'complete' : 'preflight',
      status,
      progress: status === 'succeeded' ? 1 : null,
      downloaded_bytes: 0,
      total_bytes: null,
      message: '',
      log_path: `~/.local/share/inference-brain/logs/jobs/${id}.log`,
      error: outcome.error ?? null,
      result: outcome.result ?? null,
      setup: null,
    };
    this.product = { ...this.product, jobs: [...this.product.jobs, job] };
    this.emit({ kind: 'product', snapshot: this.product });
    return job;
  }

  private settle(id: JobId, status: JobSnapshot['status'], result: object | null = null): void {
    const jobs = this.product.jobs.map((job): JobSnapshot =>
      job.id === id && job.status === 'running'
        ? { ...job, status, stage: 'complete', progress: status === 'succeeded' ? 1 : job.progress, result }
        : job,
    );
    this.product = { ...this.product, jobs };
    this.emit({ kind: 'product', snapshot: this.product });
  }

  /** What the engine actions of `fixtureEngines.ts` change and the timers they run on. */
  private engineHost(): EngineHost {
    return {
      platform: this.options.platform,
      strata: strataPcOf(this.search),
      product: () => this.product,
      setRuntimes: (runtimes) => {
        // as the core does: the setup's first write, an engine installed or adopted, makes the catalog
        const catalogState = runtimes.length > 0 ? ({ state: 'present' } as const) : this.product.catalog_state;
        this.product = { ...this.product, runtimes: [...runtimes], catalog_state: catalogState };
        this.emit({ kind: 'product', snapshot: this.product });
      },
      newJob: (label, status) => this.newJob(label, status),
      patchJob: (id, patch) => {
        this.product = { ...this.product, jobs: this.product.jobs.map((job) => (job.id === id ? { ...job, ...patch } : job)) };
        this.emit({ kind: 'product', snapshot: this.product });
      },
      jobStatus: (id) => this.product.jobs.find((job) => job.id === id)?.status ?? null,
      later: (milliseconds, work) => {
        this.later(milliseconds, work);
      },
      refusal: () => {
        const refusal = this.rejectIfScripted();
        return refusal === null ? null : { words: refusal.words, result: refusal.result ?? null };
      },
    };
  }

  /** What the move of the models of one runtime (`fixtureMoveModels.ts`) reads and changes. */
  private moveHost(): MoveHost {
    return {
      product: () => this.product,
      setProduct: (next) => {
        this.product = next;
        this.emit({ kind: 'product', snapshot: this.product });
      },
      running: () => (this.dashboardNow?.status.state === 'running' ? this.dashboardNow.status.model : null),
      // The served list shows each moved row on its new runtime, as a daemon that reloaded the catalog would.
      moved: (keys, runtime) => {
        if (this.dashboardNow === null) return;
        this.showDashboard(keys.reduce((shown, key) => engineMovedDashboard(shown, key, runtime), this.dashboardNow));
      },
      shadowed: () => shadowedRows(this.search),
      refusal: () => this.rejectIfScripted()?.words ?? null,
      newJob: (label, status, outcome) => this.newJob(label, status, outcome),
    };
  }

  /** What the role actions of `fixtureRoles.ts` read and change. */
  private roleHost(): RoleHost {
    return {
      roles: () => this.roles ?? (this.dashboardNow === null ? {} : tableOf(this.dashboardNow)),
      setRoles: (table) => {
        this.roles = table;
        if (this.dashboardNow !== null) this.showDashboard(this.dashboardNow);
      },
      models: () => this.dashboardNow?.models.models.map((row) => ({ key: row.key, modes: row.runtime_mode_profile !== null })) ?? [],
      refusal: () => {
        if (this.dashboardNow === null) throw new IbError('gone', GONE);
        return this.rejectIfScripted()?.words ?? null;
      },
      newJob: (label, status, outcome) => this.newJob(label, status, outcome),
    };
  }

  /** What the context probe of `fixtureProbe.ts` reads and moves. */
  private probeHost(): ProbeHost {
    return {
      running: () => this.dashboardNow?.status.model ?? null,
      refusal: () => this.rejectIfScripted()?.words ?? null,
      newJob: (label, status, outcome) => this.newJob(label, status, outcome),
      later: (milliseconds, work) => {
        this.later(milliseconds, work);
      },
      show: () => {
        if (this.dashboardNow !== null) this.showDashboard(this.dashboardNow);
      },
    };
  }

  /** What the setup's action of `fixtureWizard.ts` reads and changes. */
  private wizardHost(): WizardHost {
    return {
      product: () => this.product,
      setProduct: (next) => {
        this.product = next;
        this.emit({ kind: 'product', snapshot: this.product });
      },
      added: () => this.added,
      addRow: (row) => {
        this.added = [...this.added, row];
        if (this.dashboardNow !== null) this.showDashboard(this.dashboardNow);
      },
      newJob: (label, status, outcome) => this.newJob(label, status, outcome),
      refusal: () => {
        const refusal = this.rejectIfScripted();
        return refusal === null ? null : { words: refusal.words, result: refusal.result ?? null };
      },
    };
  }

  /** What the archive actions of `fixtureArchive.ts` read and change. */
  private archiveHost(): ArchiveHost {
    return {
      dashboard: () => this.dashboardNow,
      show: (dashboard) => {
        this.showDashboard(dashboard);
      },
      product: () => this.product,
      setProduct: (next) => {
        this.product = next;
        this.emit({ kind: 'product', snapshot: this.product });
      },
      refusal: () => this.rejectIfScripted()?.words ?? null,
      newJob: (label, status, outcome) => this.newJob(label, status, outcome),
    };
  }

  /** What the removal of a model of `fixtureModelRemoval.ts` reads and changes. */
  private removalHost(): RemovalHost {
    return {
      listed: () => (this.dashboardNow === null ? [] : this.fresh(this.dashboardNow).models.models.map((row) => row.key)),
      remove: (key) => {
        this.removed = new Set([...this.removed, key]);
        if (this.dashboardNow !== null) this.showDashboard(this.dashboardNow);
      },
      product: () => this.product,
      setProduct: (next) => {
        this.product = next;
        this.emit({ kind: 'product', snapshot: this.product });
      },
      refusal: () => this.rejectIfScripted()?.words ?? null,
      newJob: (label, status, outcome) => this.newJob(label, status, outcome),
    };
  }

  /** What the one-button setup of `fixturePairSetup.ts` reads and changes. */
  private pairSetupHost(): PairSetupHost {
    const engine = this.engineHost();
    return {
      product: () => this.product,
      wizard: this.wizardHost(),
      setRuntimes: (runtimes) => {
        engine.setRuntimes(runtimes);
      },
      // the driver is the newest job, as the service lists its jobs
      newDriver: (label) => {
        const job = this.newJob(label, 'running');
        this.product = { ...this.product, jobs: [job, ...this.product.jobs.filter((other) => other.id !== job.id)] };
        return job;
      },
      patchJob: (id, patch) => {
        engine.patchJob(id, patch);
      },
      jobStatus: (id) => engine.jobStatus(id),
      later: (milliseconds, work) => {
        engine.later(milliseconds, work);
      },
      startModel: (key) => {
        void this.dispatch({ action: 'control', command: { action: 'start_model', model: key, preset: 'balanced', port: null } });
      },
    };
  }

  /** What the images switch of `fixtureVision.ts` reads and changes. */
  private visionHost(): VisionHost {
    return {
      facts: (key) => {
        const row = this.dashboardNow === null ? undefined : this.fresh(this.dashboardNow).models.models.find((candidate) => candidate.key === key);
        const offer = this.product.catalog.models.find((candidate) => candidate.key === key)?.vision ?? null;
        return row === undefined || offer === null ? null : { reads: row.vision, offer };
      },
      newJob: (label, status, outcome) => this.newJob(label, status, outcome),
      patchJob: (id, patch) => {
        this.engineHost().patchJob(id, patch);
      },
      jobStatus: (id) => this.engineHost().jobStatus(id),
      later: (milliseconds, work) => {
        this.later(milliseconds, work);
      },
      refresh: () => {
        if (this.dashboardNow !== null) this.showDashboard(this.dashboardNow);
        this.emit({ kind: 'product', snapshot: this.product });
      },
    };
  }

  /** What the hibernation policy and the daemon restart of `fixtureSettings.ts` read and change. */
  private settingsHost(): SettingsHost {
    return {
      dashboard: () => this.dashboardNow,
      show: (dashboard) => {
        this.showDashboard(dashboard);
      },
      connect: (state) => {
        this.push({ kind: 'connection', state });
      },
      refusal: () => this.rejectIfScripted()?.words ?? null,
      newJob: (label, status, outcome) => this.newJob(label, status, outcome),
      later: (milliseconds, work) => {
        this.later(milliseconds, work);
      },
    };
  }

  /** What the Hugging Face actions of `fixtureHuggingFace.ts` read and change. */
  private hubHost(): HubHost {
    return {
      ...this.engineHost(),
      refusal: () => this.rejectIfScripted()?.words ?? null,
      addModel: (add, repo, path) => addDownloaded(this.wizardHost(), add, repo, path),
      markDownloaded: (repo, file, bytes) => {
        markArchivedDownloaded(this.archiveHost(), repo, file, bytes);
      },
      tell: (notice) => {
        this.emit({ kind: 'notice', notice });
      },
    };
  }

  async dispatch(action: ProductAction): Promise<JobId> {
    this.recorded.push(`dispatch ${action.action}`);
    if (action.action === 'sample_inference') return this.sample(action.model);
    const probed = this.probe.play(this.probeHost(), action);
    if (probed !== null) return probed;
    const update = this.appUpdate.play(action);
    if (update !== null) return update;
    const played = playEngineAction(this.engineHost(), action) ?? playMoveModels(this.moveHost(), action) ?? playRoleAction(this.roleHost(), action) ?? playWizardAction(this.wizardHost(), action) ?? playRemovalAction(this.removalHost(), action) ?? playArchiveAction(this.archiveHost(), action, Date.now()) ?? this.hub.play(this.hubHost(), action) ?? this.vision.play(this.visionHost(), action);
    if (played !== null) return played;
    if (action.action !== 'control') return this.play(action);
    const priced = this.ledger.play(action);
    if (priced !== null) return priced;
    const settings = playSettingsAction(this.settingsHost(), action);
    if (settings !== null) return settings;
    if (this.dashboardNow === null) throw new IbError('gone', GONE);
    const command = action.command;
    const refusal = this.rejectIfScripted();
    if (refusal !== null) return this.newJob(command.action, 'failed', { error: refusal.words, result: refusal.result }).id;
    if (command.action === 'restart_if_current') {
      const { state, model, transition } = this.dashboardNow.status;
      if (state !== 'running' || model !== command.model || (transition?.state === 'running' && transition.requested_model !== model)) {
        return this.newJob(command.action, 'succeeded', { result: { ok: true, restarted: false } }).id;
      }
    }
    if (command.action === 'start_model' || command.action === 'restart' || command.action === 'restart_if_current') {
      const checked = await this.checkMemory(command);
      if (checked.refused !== null) return checked.refused;
      if (command.action === 'start_model') return this.switchTo(command.model, undefined, checked.reply);
      return this.switchTo(this.dashboardNow.status.model ?? '', (ready) => restartedDashboard(ready, this.product), checked.reply);
    }
    if (command.action === 'fallback') {
      const key = fallbackKey(this.dashboardNow);
      return key === null ? this.newJob(command.action, 'failed', { error: NO_FALLBACK_WORDS }).id : this.switchTo(key);
    }
    if (command.action === 'shutdown') return this.shutDown();
    if (command.action === 'unload') {
      const stopped = await this.source('stopped-by-user');
      if (stopped.dashboard !== null) this.showDashboard(stopped.dashboard);
    }
    if (command.action === 'set_model_loading') {
      const { dashboard } = command.paused ? await this.source('stopped-by-user') : { dashboard: this.dashboardNow };
      if (dashboard !== null) this.showDashboard({ ...dashboard, status: { ...dashboard.status, model_loading_paused: command.paused } });
    }
    return this.newJob(command.action, 'succeeded').id;
  }

  /**
   * An action that changes something: its effect on the snapshot (`fixtureActions.ts`), then its
   * job. A scripted refusal fails the job and leaves the snapshot as it was.
   */
  private play(action: ProductAction): JobId {
    const refusal = this.rejectIfScripted();
    const effect = refusal === null ? (this.keyring.play(action, this.product) ?? applyAction(this.product, action)) : { product: this.product, result: null, error: refusal.words };
    this.product = effect.product;
    if (effect.error !== null) return this.newJob(action.action, 'failed', { error: effect.error }).id;
    // A saved name shows in the model list at once, as the daemon's reload would show it.
    if (action.action === 'edit_model' && this.dashboardNow !== null) this.showDashboard(renamedDashboard(this.dashboardNow, action));
    // A saved engine switch shows the row on its new runtime, as a daemon that reloaded the catalog would.
    if (action.action === 'set_model_engine' && this.dashboardNow !== null) {
      const runtime = effect.product.runtimes.find((candidate) => candidate.id === action.runtime);
      if (runtime !== undefined) this.showDashboard(engineMovedDashboard(this.dashboardNow, action.key, runtime));
    }
    // a saved default or fallback is what the daemon serves once it has reloaded the catalog
    if ((action.action === 'save_settings' || action.action === 'set_default_model') && this.dashboardNow !== null) {
      this.showDashboard(withSavedDefaults(this.dashboardNow, effect.product.catalog.settings));
    }
    // The action wrote the product's catalog: the service publishes a new snapshot, and the window
    // re-reads what depends on it (the model page's preview of the row, its engine words).
    this.emit({ kind: 'product', snapshot: this.product });
    return this.newJob(action.action, 'succeeded', { result: effect.result }).id;
  }

  /**
   * The memory check of a start (`?preflight=`): a refusal as the failed job the daemon's `409` makes
   * (the sentence and the figures), or the reply of a start that goes ahead with its warning.
   */
  private async checkMemory(command: Extract<ControlAction, { action: 'start_model' | 'restart' | 'restart_if_current' }>): Promise<{ refused: JobId | null; reply: FixtureSwitchReply | null }> {
    const model = command.action === 'start_model' ? command.model : (this.dashboardNow?.status.model ?? '');
    const preview = this.preflight === 'off' ? null : await this.preview(model, []).catch(() => null);
    const finding = preview === null ? null : judgeStart(this.preflight, preview, command);
    if (finding?.kind === 'refused') {
      return { refused: this.newJob(command.action, 'failed', { error: finding.body.error, result: finding.body }).id, reply: null };
    }
    return { refused: null, reply: finding?.reply ?? null };
  }

  /** A sample request: one canned answer after the scenario's own time, as the job's result. */
  private sample(model: string): JobId {
    const refusal = this.rejectIfScripted();
    // A scripted refusal may carry the code the service sends beside its words (`error_code`).
    if (refusal !== null) return this.newJob('sample', 'failed', { error: refusal.words, ...(refusal.result === undefined ? {} : { result: refusal.result }) }).id;
    const job = this.newJob(`sample ${model}`, 'running');
    const response = SAMPLE_REPLY[this.options.lang];
    this.later(this.currentName === 'notel' ? SAMPLE_SLOW_MS : SAMPLE_MS, () => {
      this.settle(job.id, 'succeeded', { model, response });
    });
    return job.id;
  }

  /** A switch: `loading` now, `ready` after SWITCH_MS, with the job running in between. `ending` moves what it ends with (a restart runs the catalog's new settings). */
  private async switchTo(model: string, ending: (ready: Dashboard) => Dashboard = (ready) => ready, reply: FixtureSwitchReply | null = null): Promise<JobId> {
    const [loading, ready] = await Promise.all([this.source('loading'), this.source('ready')]);
    if (loading.dashboard === null || ready.dashboard === null) throw new IbError('failed', 'No scenario to play.');
    const end = ready.dashboard;
    const job = this.newJob(`start ${model}`, 'running');
    this.showDashboard(retarget(loading.dashboard, model));
    this.later(SWITCH_MS, () => {
      this.showDashboard(ending(retarget(end, model)));
      this.settle(job.id, 'succeeded', reply);
    });
    return job.id;
  }

  /** `shutdown`: no daemon answers afterwards (the `daemon-gone` scenario), and the job that asked has ended well. */
  private async shutDown(): Promise<JobId> {
    // the scenario brings its own snapshot, so the job is made after it and not before
    await this.setScenario('daemon-gone');
    return this.newJob('shutdown', 'succeeded', { result: SHUTDOWN_RESULT }).id;
  }

  cancelJob(id: JobId): Promise<void> {
    this.recorded.push('cancelJob');
    // the driver of a one-button setup ends with its parts told apart; any other job just ends
    if (!this.pairSetup.cancel(id)) this.settle(id, 'cancelled');
    return Promise.resolve();
  }

  // --- the rest of the surface ------------------------------------------------------------------

  /** The picker has no window in a browser: it answers with a path of a synthetic model. */
  pickPath(kind: 'file' | 'folder'): Promise<string | null> {
    this.recorded.push(`pickPath ${kind}`);
    return Promise.resolve(kind === 'file' ? '~/models/picked-model/picked-model-q4.gguf' : '~/models/picked-model');
  }

  private record(call: string): Promise<void> {
    this.recorded.push(call);
    return Promise.resolve();
  }

  /**
   * The library's proposal stands in as the file's name without its quantisation words: the fixture
   * reads no header (`product::proposed_name` does).
   */
  modelName(path: string): Promise<string> {
    this.recorded.push('modelName');
    const last = path.replace(/[\\/]+$/, '').split(/[\\/]/).pop() ?? '';
    return Promise.resolve(last.replace(/\.gguf$/i, '').replace(/[-.](?:UD-)?(?:I?Q\d\w*|BF16|F16|F32|MXFP4)$/i, ''));
  }

  /** `taken=8083,9000` names the ports another program holds; none by default. */
  portTaken(port: number): Promise<boolean> {
    this.recorded.push('portTaken');
    const taken = (new URLSearchParams(this.search).get('taken') ?? '').split(',').filter((word) => word !== '');
    return Promise.resolve(taken.includes(String(port)));
  }

  readonly token = {
    copy: () => this.record('token.copy'),
    reveal: () => {
      this.recorded.push('token.reveal');
      return Promise.resolve({ value: FIXTURE_TOKEN });
    },
    // The daemon takes the new key up at once; `takeup=0` plays a daemon that cannot, which the
    // shell says in a notice, and the fixture says it too.
    regenerate: async () => {
      const takenUp = new URLSearchParams(this.search).get('takeup') !== '0';
      if (!takenUp) this.emit({ kind: 'notice', notice: { kind: 'token_regenerated' } });
      await this.record('token.regenerate');
      return takenUp;
    },
  };

  readonly daemon = {
    start: async (): Promise<void> => {
      this.recorded.push('daemon.start');
      const refusal = this.takeRefusal();
      if (refusal !== null) throw new IbError('refused', refusal.words);
      if (this.connection !== 'gone') return;
      // The daemon answers a moment later, with no model loaded.
      await new Promise<void>((resolve) => {
        this.later(START_AGAIN_MS, () => {
          void this.setScenario('stopped-by-user').then(resolve);
        });
      });
    },
  };

  readonly lease = {
    revoke: async (): Promise<void> => {
      this.recorded.push('lease.revoke');
      const refusal = this.takeRefusal();
      if (refusal !== null) throw new IbError('refused', refusal.words);
      const status = this.dashboardNow?.status;
      if (status === undefined || status.lease.holders.length === 0) return;
      // Every lease ends and the model loads again.
      const model = status.transition?.requested_model ?? this.dashboardNow?.models.default_model ?? '';
      await this.switchTo(model);
    },
  };

  readonly prefs = {
    get: () => Promise.resolve(this.prefsNow),
    set: (prefs: UiPrefs) => {
      this.prefsNow = prefs;
      return this.record('prefs.set');
    },
  };

  /** The engine facts of the fixtures (`engines.ts`): `facts=off` takes them away, `facts=nofeed` leaves them with no source of newer versions, `offers=none` is a feed that names nothing newer, `offers=slow` answers the switch and a check late. */
  private readonly engineSlice = {
    facts: () => Promise.resolve(this.engineFactsNow()),
    setOffers: (enabled: boolean) => {
      this.offers = enabled;
      const written = this.record(`engines.setOffers ${String(enabled)}`);
      // A product service that answers slowly: the window has time to say it is looking.
      return offersMode(this.search) === 'slow' ? this.settles(750).then(() => written) : written;
    },
    /** A check of the release feeds: it looks nothing up in the fixture, it answers with the facts as they stand. */
    checkNow: () => {
      this.recorded.push('engines.checkNow');
      const answered = this.engineFactsNow();
      return offersMode(this.search) === 'slow' ? this.settles(750).then(() => answered) : Promise.resolve(answered);
    },
  };

  /** The update of the app itself (`fixtureAppUpdate.ts`); `?update=` scripts it. */
  private readonly appUpdate = new AppUpdateFixture(this.search, {
    newJob: (label, status) => this.newJob(label, status),
    patchJob: (id, patch) => {
      this.engineHost().patchJob(id, patch);
    },
    jobStatus: (id) => this.engineHost().jobStatus(id),
    later: (milliseconds, work) => {
      this.later(milliseconds, work);
    },
    quit: () => this.shell.quit(),
  });
  readonly updates = this.appUpdate.slice;

  /** The facts of this moment, as `engineFacts` makes them from the product and the options of the page. */
  private engineFactsNow(): EngineFacts {
    return engineFacts(this.product, this.options.platform, this.offers, this.options.facts !== 'nofeed', this.options.facts === 'cpubuild', this.options.facts === 'unreadable', offersMode(this.search) !== 'none');
  }

  get engines(): typeof this.engineSlice | undefined {
    return this.options.facts === 'off' ? undefined : this.engineSlice;
  }

  /** Where an engine's program is in a folder (`locate.ts`, `fixtureEngines.ts`); an older shell, `facts=off`, has none. */
  private readonly locateSlice = {
    runtime: (backend: string, path: string) => {
      this.recorded.push(`locate ${backend} ${path}`);
      return locateRuntime(backend, path);
    },
  };

  get locate(): typeof this.locateSlice | undefined {
    return this.options.facts === 'off' ? undefined : this.locateSlice;
  }

  /** What the Activity screen reads beyond the dashboard (`activity.ts`); `?activity=off` is a daemon with none of it. */
  readonly activity = activityFixture(
    {
      now: () => Date.now(),
      leaseSinceMs: () => {
        const holders = this.dashboardNow === null ? [] : this.fresh(this.dashboardNow).status.lease.holders;
        return holders.length === 0 ? null : Math.min(...holders.map((holder) => holder.since_ms));
      },
    },
    activityOptions(typeof location === 'undefined' ? '' : location.search),
  );

  /**
   * The energy ledger and the tariff of the fixture daemon (`fixtureEnergy.ts`): `?energy=` shapes the PC it
   * measures, `?price=none` starts without a price, and `set_tariff` / `clear_tariff` change the price the
   * dashboard and every cost then show.
   */
  private readonly ledger = new EnergyFixture(energyOptions(this.search), {
    now: () => Date.now(),
    model: () => {
      const dashboard = this.dashboardNow;
      const key = dashboard?.status.model ?? dashboard?.models.default_model ?? null;
      const row = dashboard?.models.models.find((candidate) => candidate.key === key);
      return key === null ? null : { key, name: row?.display_name ?? key };
    },
    refusal: () => this.rejectIfScripted()?.words ?? null,
    newJob: (label, status, outcome) => this.newJob(label, status, outcome),
    show: () => {
      if (this.dashboardNow !== null) this.showDashboard(this.dashboardNow);
    },
  });

  /** What the energy screens read beyond the dashboard (`energy.ts`); `?energy=off` is a daemon without a ledger. */
  readonly energy = this.ledger.slice();

  /** The one-button setup of a recommended pair (`pairs.ts`); `?pairsetup=` scripts how it goes, `off` is a build without it. */
  private pairSetupMemo: PairSetupFixture | null = null;

  /** Made at its first use: it reads the options, which the constructor sets after the fields. */
  private get pairSetup(): PairSetupFixture {
    this.pairSetupMemo ??= new PairSetupFixture(pairSetupScenario(this.search), this.pairSetupHost(), () => this.rejectIfScripted()?.words ?? null, (request) => this.hub.folderSetup(this.product, request));
    return this.pairSetupMemo;
  }

  get pairs(): PairsApi | undefined {
    return this.pairSetup.slice;
  }

  /** What the setup wizard reads beyond the snapshot (`setup.ts`, `recipes.ts`); `?setup=off` is a daemon with neither. */
  private readonly setupOptions = setupOptions(typeof location === 'undefined' ? '' : location.search);
  readonly setup = setupSlice(this.setupOptions);
  readonly recipes = recipesSlice(this.setupOptions);

  /** The figures of the day (`roleUsage.ts`) with the mockup's numbers: requests per role and the day's switches. */
  readonly roleUsage = {
    today: () => Promise.resolve(fixtureUsage(this.roles ?? (this.dashboardNow === null ? {} : tableOf(this.dashboardNow)), Date.now())),
  };

  /**
   * What the real shell reads from the dashboard and the backend's capabilities: a model runs and
   * its backend can save a state. The fixture's backends are all llama.cpp, so a model that runs is
   * a stop that saves.
   */
  private savesOnQuit(): boolean {
    const status = this.dashboardNow?.status;
    return status?.state === 'running' && status.model !== null;
  }

  /** What the Expert view reads beyond the preview (`expert.ts`); `?expert=off` is a daemon that has none of it. */
  private readonly expertSlice = expertSlice(
    (modelKey, edits, args, reader, unset) => {
      const document = this.current.preview;
      if (document === null) throw new IbError('refused', 'This scenario has no catalog row to preview.');
      return this.expertView(document, modelKey, edits, args, reader, unset);
    },
    (modelKey) => factsOf(modelKey, this.dashboardNow?.models.models.find((row) => row.key === modelKey)?.engine_family ?? '', this.expertOptions.sparse),
  );

  get expert(): typeof this.expertSlice | undefined {
    return this.expertOptions.sliceOn ? this.expertSlice : undefined;
  }

  /**
   * The per-option prices of the model page (`costs.ts`, `fixtureCosts.ts`): one answer per
   * candidate, from the scenario's preview document and the fixture's own placement figures.
   * `?costs=off` is a shell of an older build that prices nothing, and the page then says what it
   * cannot tell.
   */
  /** The fixture's `profile_costs` door, handed out once: a page that keeps what it read keeps the
   * same object, and a hook that follows the door's identity asks for nothing new. */
  private costsSlice: CostsApi | null = null;

  get costs(): CostsApi | undefined {
    if (!this.expertOptions.sliceOn || this.expertOptions.costsOn === false) return undefined;
    if (this.costsSlice !== null) return this.costsSlice;
    const slice: CostsApi = {
      costs: (modelKey: string, candidates: readonly CostCandidate[]) => {
        this.recorded.push(`costs ${modelKey}`);
        const row = this.dashboardNow?.models.models.find((candidate) => candidate.key === modelKey);
        const layers = factsOf(modelKey, row?.engine_family ?? 'llama-cpp', this.expertOptions.sparse).layers ?? undefined;
        // Every candidate is priced over the page's own preview of that launch: the rail's card, the
        // other programs on it, the row's knobs and the engine's cache types. A scenario with no row
        // to preview is an **answer** of refusal, as the shell's command is: a page that reads the
        // prices of a screen it did not open must not be left with a line thrown in its console.
        try {
          return Promise.resolve(fixtureCosts((edits) => this.previewOf(modelKey, edits), modelKey, candidates, layers ?? undefined));
        } catch (reason) {
          return Promise.reject(reason instanceof Error ? reason : new IbError('refused', 'This scenario has no catalog row to price.'));
        }
      },
    };
    this.costsSlice = slice;
    return slice;
  }

  /**
   * The crash folder this scenario names (`status.last_crash_log_dir`), answered as the shell answers
   * it (`crash.ts`, `fixtureCrash.ts`): its lines of the backend, oldest first, and a refusal in words
   * for any folder the daemon did not name. The call is deferred on purpose: a door of the seam
   * rejects, it never throws at the call site, so a page that awaits it and a page that catches its
   * promise behave the same as they do over the real shell.
   */
  readonly crash = {
    summary: (path: string): Promise<CrashSummary> =>
      Promise.resolve(null).then(() => crashSummaryOf(this.dashboardNow, path)),
  };

  readonly shell = {
    hide: () => {
      this.emit({ kind: 'window', state: { visible: false, focused: false } });
      return this.record('shell.hide');
    },
    quit: () => {
      this.emit({ kind: 'quit-progress', elapsedS: 0, savesState: this.savesOnQuit() });
      return this.record('shell.quit');
    },
    forceQuit: () => this.record('shell.forceQuit'),
    openLogs: () => this.record('shell.openLogs'),
    openModelsFolder: () => this.record('shell.openModelsFolder'),
    openCrashFolder: () => this.record(OPEN_CRASH_FOLDER_CALL),
    openTerminalDashboard: () => this.record('shell.openTerminalDashboard'),
    appReady: () => this.record('shell.appReady'),
    pickFolder: (title: string) => {
      this.recorded.push(`shell.pickFolder ${title}`);
      return Promise.resolve(this.folder);
    },
  };
}

/** The fixture API for `options`, starting in its scenario. `source` reads scenario files. */
export async function createFixtureApi(
  options: FixtureOptions,
  source: ScenarioSource = loadScenario,
): Promise<FixtureApi> {
  return new Fixture(options, await source(options.scenario), source);
}

/** The page of the fixture build: the options from the address, the API, the mark, the handle. */
export async function startFixturePage(): Promise<FixtureApi> {
  const options = parseFixtureOptions(window.location.search);
  const api = await createFixtureApi(options);
  installFixtureChrome(document, options);
  if (options.switcher) {
    mountSwitcher(document, options, (query) => {
      window.location.search = query;
    });
  }
  // Specs reach the API and the handle through this one name.
  Reflect.set(window, 'ibFixture', api);
  document.documentElement.setAttribute('data-fixture-ready', 'true');
  return api;
}
