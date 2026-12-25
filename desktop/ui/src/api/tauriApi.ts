// `IbApi` over Tauri: every call is a typed command of the shell, every push is an `ib://` event.
// The window never talks to the daemon or to the network. Replies are parsed with the schemas here,
// once, at the edge. Nothing in this file puts a reply or an event payload in a message: the token
// comes back through `token_reveal` alone, and an error carries the shell's own words.
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { z } from 'zod';

import { IbError, type IbApi } from './api';
import {
  ConnectionStateSchema,
  CredentialsViewSchema,
  DashboardEventSchema,
  DashboardSchema,
  GatewayInfoSchema,
  JobSnapshotSchema,
  NoticeSchema,
  ProductSnapshotSchema,
  SessionLanguageSchema,
  TelemetryHistorySchema,
  TelemetryRequestsSchema,
  UiPrefsSchema,
  WindowStateSchema,
} from './schemas';
import { ProfileFactsSchema } from './expert';
import { CrashSummarySchema } from './crash';
import { EnergyHistorySchema } from './energy';
import { AppUpdateSchema } from './appUpdate';
import { EngineFactsSchema } from './engines';
import { ProfilePreviewSchema, editsPayload } from './preview';
import { CostPreviewSchema } from './costs';
import { RoleUsageSchema } from './roleUsage';
import { RecipeFitSchema, RecipeSchema } from './recipes';
import { LocatedRuntimeSchema } from './locate';
import { FoundInstallSchema } from './setup';
import type { IbEvent } from './types';

/** The commands of the shell (desktop/src-tauri/src/commands). */
const COMMAND = {
  dashboard: 'dashboard',
  telemetryHistory: 'telemetry_history',
  telemetryRequests: 'telemetry_requests',
  gateway: 'gateway',
  credentials: 'credentials',
  roleUsage: 'role_usage',
  energyHistory: 'energy_history',
  dispatch: 'product_dispatch',
  cancel: 'product_cancel',
  snapshot: 'product_snapshot',
  tokenCopy: 'token_copy',
  tokenReveal: 'token_reveal',
  tokenRegenerate: 'token_regenerate',
  portTaken: 'port_taken',
  modelName: 'model_name',
  preview: 'profile_preview',
  profileFacts: 'profile_facts',
  costs: 'profile_costs',
  scanInstalls: 'scan_installs',
  locateRuntime: 'locate_runtime',
  recipesList: 'recipes_list',
  recipesFit: 'recipes_fit',
  setupPair: 'setup_pair',
  setupModelFolder: 'setup_model_folder',
  engineFacts: 'engine_facts',
  engineOffersSet: 'engine_offers_set',
  engineReleaseCheck: 'engine_release_check',
  appUpdate: 'app_update',
  appUpdateCheck: 'app_update_check',
  appUpdateSet: 'app_update_set',
  appUpdateInstall: 'app_update_install',
  prefsGet: 'prefs_get',
  prefsSet: 'prefs_set',
  sessionLanguage: 'session_language',
  hide: 'window_hide',
  quit: 'quit_app',
  forceQuit: 'force_quit',
  openLogs: 'open_logs',
  openModelsFolder: 'open_models_folder',
  crashSummary: 'crash_summary',
  openCrashFolder: 'open_crash_folder',
  openTerminal: 'open_terminal_dashboard',
  appReady: 'app_ready',
  daemonStart: 'daemon_start',
  leaseRevoke: 'lease_revoke',
} as const;

/** The dialog plugin's picker: not a command of the app (the capability file grants `dialog:allow-open`). */
const PICKER = 'plugin:dialog|open';

/** The events the shell emits. */
const EVENT = {
  dashboard: 'ib://dashboard',
  product: 'ib://product',
  productJobs: 'ib://product-jobs',
  connection: 'ib://connection',
  window: 'ib://window',
  notice: 'ib://notice',
  quit: 'ib://quit-progress',
  quitAsk: 'ib://quit-ask',
} as const;

const QuitProgressSchema = z.object({ elapsed_s: z.number(), saves_state: z.boolean().optional() });
const QuitAskSchema = z.object({ label: z.string(), downloaded_bytes: z.number(), total_bytes: z.number().nullable() });

/** What a rejected command carries: a string, or an object with the shell's `message`. */
function words(rejection: unknown): string {
  if (typeof rejection === 'string') return rejection;
  if (typeof rejection === 'object' && rejection !== null && 'message' in rejection) {
    if (typeof rejection.message === 'string') return rejection.message;
  }
  return 'The shell refused the request.';
}

/**
 * The dialog plugin's own command (`dialog:allow-open` of the capability): one folder, or `null` when
 * the person closes the dialog. The plugin answers with the path as a string.
 */
async function pickFolder(title: string): Promise<string | null> {
  const chosen = await call('plugin:dialog|open', { options: { directory: true, multiple: false, title } });
  return typeof chosen === 'string' ? chosen : null;
}

/** The shell's `kind` of a rejected command (`{ message, kind }`), or `null` for a rejection that carries none. */
function shellKind(rejection: unknown): string | null {
  if (typeof rejection === 'object' && rejection !== null && 'kind' in rejection && typeof rejection.kind === 'string') {
    return rejection.kind;
  }
  return null;
}

/** The raw argument a `raw_*` refusal names (`{ option, value }` beside the `kind`), or `null`. */
function refusedArgument(rejection: unknown): IbError['argument'] {
  if (typeof rejection !== 'object' || rejection === null || !('option' in rejection) || typeof rejection.option !== 'string') return null;
  const value = 'value' in rejection && typeof rejection.value === 'string' ? rejection.value : null;
  return { option: rejection.option, value };
}

async function call(command: string, args?: Record<string, unknown>): Promise<unknown> {
  try {
    return await invoke<unknown>(command, args);
  } catch (rejection) {
    throw new IbError('refused', words(rejection), shellKind(rejection), refusedArgument(rejection));
  }
}

/** A reply read with `schema`; the error names the keys that failed, never the values. */
function read<T extends z.ZodType>(schema: T, reply: unknown, what: string): z.output<T> {
  const parsed = schema.safeParse(reply);
  if (!parsed.success) {
    const keys = parsed.error.issues.map((issue) => issue.path.join('.')).join(', ');
    throw new IbError('invalid', `The reply to ${what} is not readable (${keys}).`);
  }
  return parsed.data;
}

function toEvent<T extends z.ZodType>(
  schema: T,
  source: string,
  make: (value: z.output<T>) => IbEvent,
  payload: unknown,
): IbEvent {
  const parsed = schema.safeParse(payload);
  if (parsed.success) return make(parsed.data);
  return { kind: 'invalid', source, detail: parsed.error.issues.map((issue) => issue.path.join('.')).join(', ') };
}

function listeners(): readonly [string, (payload: unknown) => IbEvent][] {
  return [
    [EVENT.dashboard, (p) => toEvent(DashboardEventSchema, EVENT.dashboard, (dashboard) => ({ kind: 'dashboard', dashboard }), p)],
    [EVENT.product, (p) => toEvent(ProductSnapshotSchema, EVENT.product, (snapshot) => ({ kind: 'product', snapshot }), p)],
    [EVENT.productJobs, (p) => toEvent(z.array(JobSnapshotSchema), EVENT.productJobs, (jobs) => ({ kind: 'product-jobs', jobs }), p)],
    [EVENT.connection, (p) => toEvent(ConnectionStateSchema, EVENT.connection, (state) => ({ kind: 'connection', state }), p)],
    [EVENT.window, (p) => toEvent(WindowStateSchema, EVENT.window, (state) => ({ kind: 'window', state }), p)],
    [EVENT.notice, (p) => toEvent(NoticeSchema, EVENT.notice, (notice) => ({ kind: 'notice', notice }), p)],
    [EVENT.quit, (p) => toEvent(QuitProgressSchema, EVENT.quit, (value) => ({ kind: 'quit-progress', elapsedS: value.elapsed_s, savesState: value.saves_state ?? false }), p)],
    [EVENT.quitAsk, (p) => toEvent(QuitAskSchema, EVENT.quitAsk, (value) => ({ kind: 'quit-ask', label: value.label, downloadedBytes: value.downloaded_bytes, totalBytes: value.total_bytes }), p)],
  ];
}

export function createTauriApi(): IbApi {
  const nothing = async (command: string, args?: Record<string, unknown>): Promise<void> => {
    await call(command, args);
  };
  const subscribers = new Set<(event: IbEvent) => void>();
  // What `app_ready` answered before anyone was listening: told to the first one that listens.
  let unheard: IbEvent | null = null;
  // How many connection events the shell has sent this page. The answer of `app_ready` is read on
  // another thread than the poller's events, and the reply and an event are not ordered: an event
  // that comes while the question is out is newer than, or the same as, what the answer says.
  let connectionEvents = 0;
  const tell = (event: IbEvent): void => {
    if (subscribers.size === 0) unheard = event;
    for (const subscriber of [...subscribers]) subscriber(event);
  };
  return {
    subscribe(handler) {
      subscribers.add(handler);
      if (unheard !== null) {
        const held = unheard;
        unheard = null;
        handler(held);
      }
      const stops = listeners().map(([name, convert]) =>
        listen<unknown>(name, (message) => {
          const event = convert(message.payload);
          if (event.kind === 'connection') connectionEvents += 1;
          handler(event);
        }),
      );
      return () => {
        subscribers.delete(handler);
        for (const stop of stops) void stop.then((unlisten) => { unlisten(); });
      };
    },
    async dashboard() {
      return read(DashboardSchema, await call(COMMAND.dashboard), 'the dashboard');
    },
    async telemetryHistory() {
      return read(TelemetryHistorySchema, await call(COMMAND.telemetryHistory), 'the speed history');
    },
    async telemetryRequests() {
      return read(TelemetryRequestsSchema, await call(COMMAND.telemetryRequests), 'the request history');
    },
    async gateway() {
      return read(GatewayInfoSchema, await call(COMMAND.gateway), 'the gateway');
    },
    async credentials() {
      return read(CredentialsViewSchema, await call(COMMAND.credentials), 'the credentials');
    },
    async dispatch(action) {
      return read(z.string(), await call(COMMAND.dispatch, { action }), 'the job');
    },
    cancelJob: (id) => nothing(COMMAND.cancel, { id }),
    async productSnapshot() {
      return read(ProductSnapshotSchema, await call(COMMAND.snapshot), 'the product snapshot');
    },
    /** The day the port counted, per name it routed, and its routed switches. A daemon of a
     * build without the read answers the shell's words for a route it does not speak, and the page
     * then says what it cannot tell. */
    roleUsage: {
      async today() {
        return read(RoleUsageSchema, await call(COMMAND.roleUsage), 'the day of the port');
      },
    },
    /** The energy of one range from the daemon's ledger, priced by its tariff (`energy.ts`). A shell
     * whose daemon has no ledger rejects with the daemon's words for a route it does not speak. */
    energy: {
      async history(query) {
        return read(EnergyHistorySchema, await call(COMMAND.energyHistory, { query }), 'the energy history');
      },
    },
    /** The facts of the Engines screen, read from the files of the registered runtimes, and
     * the one switch behind them. A shell without the command rejects, and the screen then says what
     * it cannot tell. */
    engines: {
      async facts() {
        return read(EngineFactsSchema, await call(COMMAND.engineFacts), 'the engine facts');
      },
      setOffers: (enabled) => nothing(COMMAND.engineOffersSet, { enabled }),
      async checkNow() {
        return read(EngineFactsSchema, await call(COMMAND.engineReleaseCheck), 'the engine facts');
      },
    },
    updates: {
      async facts() {
        return read(AppUpdateSchema, await call(COMMAND.appUpdate), 'the app update');
      },
      async check() {
        return read(AppUpdateSchema, await call(COMMAND.appUpdateCheck), 'the app update');
      },
      async setAutomatic(automatic) {
        return read(AppUpdateSchema, await call(COMMAND.appUpdateSet, { automatic }), 'the app update');
      },
      install: () => nothing(COMMAND.appUpdateInstall),
    },
    async preview(modelKey, edits, reader, unset) {
      return read(
        ProfilePreviewSchema,
        await call(COMMAND.preview, { modelKey, edits: editsPayload(edits, unset), ...(reader === undefined ? {} : { reader }) }),
        'the preview',
      );
    },
    // The per-option memory prices of the model page: one call for every option the page draws,
    // answered from one read of the catalog and one of the model file (`profile_costs`). The document
    // is read here, at the edge, with the schema of `costs.ts`.
    costs: {
      async costs(modelKey, candidates) {
        return read(CostPreviewSchema, await call(COMMAND.costs, { modelKey, candidates }), 'the option prices');
      },
    },
    // The Expert view of a model: the preview over the raw arguments being typed (`profile_preview` with
    // `args`, the tokens of the text) and the facts behind the options (`profile_facts`). Both read the
    // catalog, the model file and the engine's installation in the shell and write nothing; both are read
    // once here, at the edge, with the schemas of `preview.ts` and `expert.ts`.
    expert: {
      async previewArgs(modelKey, edits, args, reader, unset) {
        return read(
          ProfilePreviewSchema,
          await call(COMMAND.preview, { modelKey, edits: editsPayload(edits, unset), args, ...(reader === undefined ? {} : { reader }) }),
          'the preview of the arguments',
        );
      },
      async facts(modelKey) {
        return read(ProfileFactsSchema, await call(COMMAND.profileFacts, { modelKey }), 'the facts of the model');
      },
    },
    // The crash folder the daemon named: the shell reads its bounded `raw-logs.json` and answers the
    // last lines of the backend's standard error that look like trouble (`crash.ts`). A folder that is
    // not a crash folder of this install is refused with the shell's `crash_path` kind.
    crash: {
      async summary(path) {
        return read(CrashSummarySchema, await call(COMMAND.crashSummary, { path }), 'the crash folder');
      },
    },
    // The wizard's read-only scan and the tuning recipes of this machine: each a typed command of the
    // shell over `inference_brain::desktop`, read once here, at the edge, with the schemas of
    // `setup.ts` and `recipes.ts`.
    setup: {
      async scan() {
        return read(z.array(FoundInstallSchema), await call(COMMAND.scanInstalls), 'the installs found');
      },
    },
    // Where an engine's program is in a folder the person picked: the library looks in the folder,
    // runs the program it finds once for its version and writes nothing (`locate.ts`).
    locate: {
      async runtime(backend, path) {
        return read(LocatedRuntimeSchema, await call(COMMAND.locateRuntime, { backend, path }), 'the look in the folder');
      },
    },
    recipes: {
      async list() {
        return read(z.array(RecipeSchema), await call(COMMAND.recipesList), 'the recipes');
      },
      async fit(id) {
        return read(RecipeFitSchema, await call(COMMAND.recipesFit, { id }), 'the fit of the recipe');
      },
    },
    // The one-button setup of a recommended pair: the shell runs the chain (the engine, the model, the
    // start) through the window's own actions and answers the job that carries its progress.
    pairs: {
      async setUp(request) {
        return read(z.string(), await call(COMMAND.setupPair, { request }), 'the setup');
      },
      async setUpFolder(request) {
        return read(z.string(), await call(COMMAND.setupModelFolder, { request }), 'the setup of the folder');
      },
    },
    async pickPath(kind, options) {
      const chosen = await call(PICKER, { options: { ...options, directory: kind === 'folder', multiple: false } });
      return typeof chosen === 'string' && chosen !== '' ? chosen : null;
    },
    async modelName(path) {
      return read(z.string(), await call(COMMAND.modelName, { path }), 'the proposed name');
    },
    async portTaken(port, address) {
      return read(z.boolean(), await call(COMMAND.portTaken, { port, address }), 'the port check');
    },
    token: {
      copy: () => nothing(COMMAND.tokenCopy),
      async reveal() {
        return { value: read(z.string(), await call(COMMAND.tokenReveal), 'the token') };
      },
      async regenerate() {
        return read(z.boolean(), await call(COMMAND.tokenRegenerate), 'the new key');
      },
    },
    prefs: {
      async get() {
        return read(UiPrefsSchema, await call(COMMAND.prefsGet), 'the preferences');
      },
      set: (prefs) => nothing(COMMAND.prefsSet, { prefs }),
      async session() {
        return read(SessionLanguageSchema, await call(COMMAND.sessionLanguage), 'the session language');
      },
    },
    daemon: {
      start: () => nothing(COMMAND.daemonStart),
    },
    lease: {
      revoke: () => nothing(COMMAND.leaseRevoke),
    },
    shell: {
      hide: () => nothing(COMMAND.hide),
      quit: () => nothing(COMMAND.quit),
      forceQuit: () => nothing(COMMAND.forceQuit),
      openLogs: () => nothing(COMMAND.openLogs),
      openModelsFolder: () => nothing(COMMAND.openModelsFolder),
      openCrashFolder: (path: string) => nothing(COMMAND.openCrashFolder, { path }),
      openTerminalDashboard: () => nothing(COMMAND.openTerminal),
      // The shell answers where the connection stands: the poller tells a change only, and a window
      // built after the last one went away has heard none of the changes it missed. The answer is
      // told to the page as the event it would have been, so a page that reads it and a page that
      // hears it are the same page. A connection event that arrives while the question is out
      // wins: it was sent after the answer was read or carries the same state, and the page hears
      // every change after its first event, so the answer has nothing left to add.
      async appReady() {
        const heard = connectionEvents;
        const state = read(ConnectionStateSchema.nullable(), await call(COMMAND.appReady), 'the connection');
        if (state !== null && connectionEvents === heard) tell({ kind: 'connection', state });
      },
      pickFolder,
    },
  };
}
