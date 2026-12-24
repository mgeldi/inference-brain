// The one seam between the window and everything behind it. A screen takes an `IbApi` and nothing
// else: `TauriApi` calls typed Tauri commands; `FixtureApi` answers from scenario files inside the
// page. `createApi` (index.ts) picks one by build mode.
import type { CredentialsView, Dashboard, GatewayInfo, IbEvent, JobId, ProductAction, ProductSnapshot, Revealed, TelemetryHistory, TelemetryRequests, UiPrefs } from './types';
import type { ActivityApi } from './activity';
import type { CrashApi } from './crash';
import type { EnergyApi } from './energy';
import type { AppUpdateApi } from './appUpdate';
import type { EnginesApi } from './engines';
import type { ExpertApi } from './expert';
import type { LocateApi } from './locate';
import type { PairsApi } from './pairs';
import type { KnobEdit, ProfilePreview } from './preview';
import type { StagedReader } from './vision';
import type { CostsApi } from './costs';
import type { RecipesApi } from './recipes';
import type { RoleUsageApi } from './roleUsage';
import type { SetupApi } from './setup';

/** Why a call failed, in words a person can read next to a recovery. */
export type IbErrorKind =
  /** The daemon does not answer, or is gone. */
  | 'gone'
  /** The daemon (or the shell) refused the request. */
  | 'refused'
  /** The reply is not a document this build can read. */
  | 'invalid'
  /** Anything else. */
  | 'failed';

/**
 * The words the shell sends beside a refusal of a change to the catalog (`kind` of its error,
 * `CatalogRefusal::word` in the library): the page words each in its own language and never reads
 * the sentence of the core, which names sockets and paths.
 */
export const CATALOG_REFUSALS = ['catalog_foreign', 'catalog_file', 'daemon_silent', 'catalog_moved', 'catalog_missing', 'catalog_unconfigured'] as const;
export type CatalogRefusal = (typeof CATALOG_REFUSALS)[number];

/** The refusal a shell word names, or `null` for any other word (`daemon`, `window`, none). */
export function catalogRefusalOf(shell: string | null | undefined): CatalogRefusal | null {
  return CATALOG_REFUSALS.find((word) => word === shell) ?? null;
}

export class IbError extends Error {
  readonly kind: IbErrorKind;
  /** The word the shell sent beside the refusal, when it sent one; the page branches on it, and never on `message`. */
  readonly shell: string | null;
  /** The raw argument a `raw_*` refusal names, and the value it refused, for the page's own sentence. */
  readonly argument: { readonly option: string; readonly value: string | null } | null;

  constructor(kind: IbErrorKind, message: string, shell: string | null = null, argument: IbError['argument'] = null) {
    super(message);
    this.name = 'IbError';
    this.kind = kind;
    this.shell = shell;
    this.argument = argument;
  }
}

export interface IbApi {
  /** Events from the shell; returns the function that stops them. */
  subscribe(handler: (event: IbEvent) => void): () => void;
  dashboard(): Promise<Dashboard>;
  telemetryHistory(): Promise<TelemetryHistory>;
  /**
   * The launch's finished requests past the last few (`GET /telemetry/requests`): the per-request
   * decode and prompt-read times a speed figure of a longer range is worked out of. Rejected like
   * the other reads when the daemon does not answer; an older daemon has no such route, and the
   * screens then use the requests of the dashboard alone and say what they are short of.
   */
  telemetryRequests(): Promise<TelemetryRequests>;
  gateway(): Promise<GatewayInfo>;
  /**
   * The credentials the product uses and whether the operating-system keyring holds each, by name,
   * never by value. The keyring may be locked: then the answer says so and no name is known.
   */
  credentials(): Promise<CredentialsView>;
  /** Starts a job; its progress arrives as `product` events. */
  dispatch(action: ProductAction): Promise<JobId>;
  cancelJob(id: JobId): Promise<void>;
  productSnapshot(): Promise<ProductSnapshot>;
  /**
   * Whether another program holds `port` on the loopback, in the family of `address` (the address the
   * public port is bound on): asked when a port is entered, before it is saved.
   */
  portTaken(port: number, address: string): Promise<boolean>;
  /**
   * The name the add dialog proposes for the model file or folder `path`: the one the card gets when
   * the proposal is kept (the header's `general.name`, the library's label, else the file's name
   * without its quantisation).
   */
  modelName(path: string): Promise<string>;
  /** The gateway token. The window never holds it except through `reveal`, for 30 s. */
  readonly token: {
    copy(): Promise<void>;
    reveal(): Promise<Revealed>;
    /**
     * Draws and stores a new key. `true`: the daemon took it up at once and the old key is refused;
     * `false`: the daemon checks the old key until it restarts (an older build, or none answering).
     */
    regenerate(): Promise<boolean>;
  };
  readonly prefs: {
    get(): Promise<UiPrefs>;
    set(prefs: UiPrefs): Promise<void>;
    /**
     * The language `auto` follows in this session, as the shell reads the session's locale for the
     * tray. Absent where no shell can say (the fixture): the window then reads `navigator.languages`.
     */
    session?(): Promise<'en' | 'de'>;
  };
  /** The preview of `modelKey` with `edits` staged: the estimate, the knob states, the effective
   * command, the ladder, the warnings and the diff a first lift makes. Nothing is saved, no model
   * is restarted and no daemon is asked: the library reads the catalog and the weights' metadata.
   * `reader` is the picture reader the page has staged and not applied: the estimate counts it.
   * `unset` names profile fields that leave the row before `edits` are applied (the rope fields of an
   * extension taken back); the shell is sent the object form only when there are some. */
  preview(modelKey: string, edits: readonly KnobEdit[], reader?: StagedReader, unset?: readonly string[]): Promise<ProfilePreview>;
  /**
   * What the Engines screen reads beyond the product snapshot (how far a build is tested, whether
   * its program is there, the pinned versions, the guided setup, the offers of newer versions). The
   * real shell answers it with `engine_facts`, `engine_offers_set` and `engine_release_check`; the member is absent on
   * a page whose API cannot say, and the screen then says what it cannot tell.
   */
  readonly engines?: EnginesApi;
  /** The update of the app itself (`appUpdate.ts`); a shell without it shows nothing of updates. */
  readonly updates?: AppUpdateApi;
  /**
   * What the Activity screen reads beyond the dashboard and the hour of samples (earlier leases, the
   * gateway's other counters, the log, a persisted day). Only the fixture has it until the daemon
   * does: the screen works without and says what it cannot tell.
   */
  readonly activity?: ActivityApi;
  /**
   * The energy of the CPU package and the GPU board over any range, from the daemon's ledger, priced
   * by the daemon's tariff (`energy.ts`). The real shell answers it with `energy_history`; the member
   * is absent on a page whose daemon keeps no ledger, and the energy screens then say that.
   */
  readonly energy?: EnergyApi;
  /**
   * What the Expert view of a model reads beyond the profile preview (the preview of raw arguments
   * that are not saved, the facts of the file and the build behind the options). The shell answers it
   * from the library (`profile_preview` with `args`, and `profile_facts`); a build without it leaves it
   * out, and the page works without and says what it cannot tell.
   */
  readonly expert?: ExpertApi;
  /**
   * The memory price of every option of a model row, in one read (`costs.ts`): the candidate
   * launches the page draws an option of, each answered with the estimate, the verdict and the
   * weight split the library worked out of the catalog and the model file. The real shell answers
   * it with `profile_costs`; a build without it leaves it out, and the page prices no option and
   * says what it cannot tell.
   */
  readonly costs?: CostsApi;
  /**
   * The crash folder the daemon named when a model stopped by itself (`status.last_crash_log_dir`):
   * the shell reads its few lines of the backend's standard error, bounded, and only a folder of the
   * product's own log directory (`crash.ts`, answered by `crash_summary`). The member is absent on a
   * shell that cannot read crash folders, and the window then offers no reason for a crash — it has
   * nothing to read, and says so where it says the crash.
   */
  readonly crash?: CrashApi;
  /**
   * What the Roles screen reads of the day: requests per role name and how the routed switches went.
   * The real shell answers it from `GET /gateway/usage`; the fixture answers the mockup's
   * figures. The member is absent on a page whose API cannot say — an older shell, a fixture scenario
   * without it — and the screen then says what it cannot tell.
   */
  readonly roleUsage?: RoleUsageApi;
  /**
   * The tuning recipes of this machine (`recipes.ts`): the curated suggestions of the setup wizard,
   * each with the fit the library worked out. The shell answers it with `recipes_list` and
   * `recipes_fit`; a build without it leaves it out, and the wizard works without and says what it
   * cannot tell.
   */
  readonly recipes?: RecipesApi;
  /**
   * What the setup wizard reads beyond the product snapshot: the read-only scan for installs the
   * machine already holds. The shell answers it with `scan_installs`; a build without it leaves it
   * out, and the wizard says what it cannot tell.
   */
  readonly setup?: SetupApi;
  /**
   * Where an engine's server program is in a folder the person picked, and which version it reads as
   * (`locate.ts`). The shell answers it with `locate_runtime`; a build without it leaves it out, and
   * the adopt dialog then asks for the program file itself.
   */
  readonly locate?: LocateApi;
  /**
   * The one-button setup of a recommended model and engine pair (`pairs.ts`): installs the engine,
   * downloads the model and starts it. The shell answers it with `setup_pair`; a build without it
   * leaves it out, and the recommendation step then shows its list with the button off. The same chain
   * sets up a model folder of the Hugging Face tab (`setUpFolder`, the command `setup_model_folder`); a
   * build without `pairs` leaves that button off too.
   */
  readonly pairs?: PairsApi;
  /** The native file or folder picker; `null` when the person closed it without choosing. */
  pickPath(kind: 'file' | 'folder', options?: { readonly defaultPath?: string; readonly filters?: readonly { readonly name: string; readonly extensions: readonly string[] }[] }): Promise<string | null>;
  /** The daemon the shell owns. */
  readonly daemon: {
    /** Starts it again after it has gone (attach to one that answers, else spawn and own one). Refused with words when it cannot. */
    start(): Promise<void>;
  };
  /** The GPU leases of other apps. */
  readonly lease: {
    /** The owner's override: ends every lease at once and lets the model resume. */
    revoke(): Promise<void>;
  };
  readonly shell: {
    hide(): Promise<void>;
    quit(): Promise<void>;
    forceQuit(): Promise<void>;
    openLogs(): Promise<void>;
    /**
     * The models folder of this PC, in the file manager of the desktop. The shell resolves the
     * folder from the catalog it edits (`product::models_dir_of`) and opens it: the page names no
     * path, and nothing is created for a folder that is not there.
     */
    openModelsFolder(): Promise<void>;
    /** One crash folder of this install, in the file manager of the desktop (the same door as `openLogs`, on a folder the shell has read). */
    openCrashFolder(path: string): Promise<void>;
    openTerminalDashboard(): Promise<void>;
    /** The first paint happened: the shell's watchdog stops waiting. */
    appReady(): Promise<void>;
    /** The system's folder picker, named `title`. The folder, or `null` when the person cancelled. */
    pickFolder(title: string): Promise<string | null>;
  };
}
