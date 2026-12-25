// The types of the wire documents (inferred from the schemas, so there is one definition) and of the
// requests and events the window and the shell exchange.
import type { z } from 'zod';

import type { KnobEdit } from './preview';
import type {
  ConnectionStateSchema,
  ContextProbeSchema,
  CredentialsViewSchema,
  DashboardEventSchema,
  DashboardSchema,
  FitMachineSchema,
  FitSchema,
  FitSplitSchema,
  EventsSchema,
  GatewayInfoSchema,
  GpuSchema,
  HostSchema,
  JobSnapshotSchema,
  ModelRowSchema,
  ModelSourceSchema,
  ModelsSchema,
  NoticeSchema,
  ProductSnapshotSchema,
  RuntimeRegistrationSchema,
  RuntimeSchema,
  StatusSchema,
  TelemetryHistorySchema,
  TelemetryRequestsSchema,
  TelemetrySchema,
  TransitionSchema,
  UiPrefsSchema,
  WindowStateSchema,
} from './schemas';

export type { AppUpdate } from './appUpdate';
export type Status = z.output<typeof StatusSchema>;
export type Transition = z.output<typeof TransitionSchema>;
export type ModelRow = z.output<typeof ModelRowSchema>;
/** `[models.source]` of a row: where its files came from, so an archived card can be asked again. */
export type ModelSource = z.output<typeof ModelSourceSchema>;
export type Fit = z.output<typeof FitSchema>;
export type FitMachine = z.output<typeof FitMachineSchema>;
export type FitSplit = z.output<typeof FitSplitSchema>;
export type Models = z.output<typeof ModelsSchema>;
export type Runtime = z.output<typeof RuntimeSchema>;
export type DaemonEvents = z.output<typeof EventsSchema>;
export type Telemetry = z.output<typeof TelemetrySchema>;
export type Gpu = z.output<typeof GpuSchema>;
export type ContextProbe = z.output<typeof ContextProbeSchema>;
export type Host = z.output<typeof HostSchema>;
export type Dashboard = z.output<typeof DashboardSchema>;
/** A dashboard event: the document, with `models` left out while the page holds the list of its revision. */
export type DashboardUpdate = z.output<typeof DashboardEventSchema>;
export type TelemetryHistory = z.output<typeof TelemetryHistorySchema>;
export type TelemetryRequests = z.output<typeof TelemetryRequestsSchema>;
export type GatewayInfo = z.output<typeof GatewayInfoSchema>;
export type JobSnapshot = z.output<typeof JobSnapshotSchema>;
export type RuntimeRegistration = z.output<typeof RuntimeRegistrationSchema>;
export type ProductSnapshot = z.output<typeof ProductSnapshotSchema>;
export type ConnectionState = z.output<typeof ConnectionStateSchema>;
export type WindowState = z.output<typeof WindowStateSchema>;
export type Notice = z.output<typeof NoticeSchema>;
export type UiPrefs = z.output<typeof UiPrefsSchema>;
export type CredentialsView = z.output<typeof CredentialsViewSchema>;
export type CredentialEntry = CredentialsView['entries'][number];

export type { EngineRank, EngineRanking, Reason, Route } from './ranking';
export type { StagedReader, VisionOffer } from './vision';
export type { Pair, PairMachine, PairRecommendation, PairSetupRequest, PairSpeed, PurposeList } from './pairs';

export type JobId = string;
export type JsonValue = string | number | boolean | null | JsonValue[] | { [key: string]: JsonValue };

/** What a revealed gateway token looks like to the window: shown for 30 s, never stored. */
export interface Revealed {
  readonly value: string;
}

/** `ControlAction` of src/product/types.rs: typed requests to the model supervisor. */
export type ControlAction =
  | { readonly action: 'start_supervisor' }
  | { readonly action: 'attach_supervisor'; readonly allow_lifecycle: boolean }
  | {
      readonly action: 'start_model';
      readonly model: string;
      readonly preset: string;
      readonly port: number | null;
      /** `"override": true` of `POST /switch`: starts the model although the memory preflight refused it. Absent is false. */
      readonly override?: boolean;
    }
  | { readonly action: 'unload' }
  /** `ControlAction::SetModelLoading`: pauses model loading and unloads the model that runs, or allows loads again. */
  | { readonly action: 'set_model_loading'; readonly paused: boolean }
  | { readonly action: 'restart' }
  | { readonly action: 'restart_if_current'; readonly model: string; readonly override?: boolean }
  | { readonly action: 'fallback' }
  | { readonly action: 'shutdown' }
  /**
   * `ControlAction::RestartDaemon`: the shell stops the daemon it owns and starts the idle one
   * again; the job ends when it has (up to a couple of minutes), with the result `{ restarted: true }`.
   * An attach-only window is refused in the shell's words.
   */
  | { readonly action: 'restart_daemon' }
  /**
   * `ControlAction::SetHibernation`: the policy fields beside the tag, each optional; an absent
   * one keeps what the daemon runs now. `idle_minutes` and `max_contexts` are at least 1,
   * `max_cache_bytes` is more than 0 (bytes). The daemon takes the policy up at once.
   */
  | {
      readonly action: 'set_hibernation';
      readonly enabled?: boolean;
      readonly idle_minutes?: number;
      readonly max_contexts?: number;
      readonly max_cache_bytes?: number;
    }
  /**
   * `ControlAction::SetTariff`: the electricity price, written through the daemon's own route
   * (`POST /energy/tariff`). `applies` says whether it holds from now on or for the whole history; a
   * currency other than the one in use needs the whole history. `if_absent` is the hand-over of an
   * older window's price and is not sent by a screen. The daemon takes the price up at once.
   */
  | {
      readonly action: 'set_tariff';
      readonly per_kwh: number;
      readonly currency: string;
      readonly applies: 'from_now' | 'whole_history';
      readonly if_absent?: boolean;
    }
  /** `ControlAction::ClearTariff`: removes every electricity price; the energy figures stay, the costs go. */
  | { readonly action: 'clear_tariff' }
  | { readonly action: 'mode'; readonly mode: string; readonly preserve_thinking: boolean }
  | { readonly action: 'manual_mode'; readonly params: JsonValue }
  | { readonly action: 'request'; readonly method: string; readonly path: string; readonly body: JsonValue }
  /**
   * The context probe of the Expert view (`ControlAction::ContextProbe`, a `ProbeCommand`): three typed
   * operations whose body the product service writes from a model, the preset it is loaded with and the
   * depth, under the operations lock. The window has no raw request for them (`request` is refused at
   * its door).
   */
  | { readonly action: 'context_probe'; readonly op: 'estimate'; readonly model: string; readonly preset: string }
  | { readonly action: 'context_probe'; readonly op: 'start'; readonly model: string; readonly preset: string; readonly depth: 'quick' | 'deep' }
  | { readonly action: 'context_probe'; readonly op: 'cancel' };

/** The fields of `ControlAction::SetHibernation`: each optional, an absent one is kept. */
export type HibernationEdit = Omit<Extract<ControlAction, { action: 'set_hibernation' }>, 'action'>;

/** The fields of `ControlAction::SetTariff`. */
export type TariffEdit = Omit<Extract<ControlAction, { action: 'set_tariff' }>, 'action'>;

/** `ModelDraft`: a model to add to the catalog. */
export interface ModelDraft {
  readonly key: string;
  readonly display_name: string;
  readonly backend: string;
  readonly runtime_id: string;
  readonly artifact: string;
  readonly model_ref: string | null;
  readonly context: number;
  readonly fields: JsonValue;
}

/**
 * `DownloadAdd` of src/product/types.rs: the row a download adds to the catalog once its file is
 * verified and in place. A `ModelDraft` without the file (which does not exist until the download has
 * placed it) and without `model_ref` (the repository the download came from). The key is a request: a
 * key a row has by then is numbered, never replaced.
 */
export interface DownloadAdd {
  readonly key: string;
  readonly display_name: string;
  readonly backend: string;
  readonly runtime_id: string;
  readonly context: number;
  /** Optional; the library reads an absent one as an empty object. */
  readonly fields?: JsonValue;
}

/** `BuildChoice`: which build of an engine a plan installs, and the fact about this PC that decided it. */
export interface BuildChoice {
  readonly kind: 'cpu' | 'vulkan' | 'cuda' | 'rocm' | 'unknown';
  readonly why:
    | 'nvidia_cuda'
    | 'nvidia_no_cuda'
    | 'nvidia_old_cuda'
    | 'nvidia_old_driver'
    | 'nvidia_old_card'
    | 'nvidia_driver_unknown'
    | 'card_vulkan'
    | 'amd_vulkan'
    | 'no_card'
    | 'no_vulkan_library'
    | 'no_vulkan_driver'
    | 'requested'
    | 'unknown';
}

/** `InstallPlan`: a runtime to install (the front end passes a plan the daemon side found). */
export interface InstallPlan {
  readonly id: string;
  readonly backend: string;
  readonly label: string;
  readonly version: string;
  readonly platform: 'linux' | 'windows' | 'other';
  readonly architecture: string;
  readonly source: JsonValue;
  readonly validation_args: readonly string[];
  readonly known_download_bytes: number | null;
  readonly requirements: readonly string[];
  /** Which build this plan installs and why, for an engine that comes in builds; the daemon ignores it when a plan comes back. */
  readonly build?: BuildChoice | null;
  /** The build of the engine's release this plan installs (`cuda-13.4`); it names the install's folder, so it goes back to the daemon with the plan. */
  readonly variant?: string | null;
}

/**
 * `ArchiveSource` of src/product/types.rs, the origin the archive dialog confirms and the catalog
 * writes as `[models.source]`: the repository as `owner/name`, the revision it was taken at (`null`
 * when none is known), the paths inside the repository, and the SHA-256 of each in the order of
 * `files` (empty when none was recorded — the loader refuses digests that do not match the files).
 */
export interface ArchiveSource {
  readonly repo: string;
  readonly revision: string | null;
  readonly files: readonly string[];
  readonly sha256: readonly string[];
}

/** `DownloadPart`: one more file of the model a `download_model` fetches. */
export interface DownloadPart {
  readonly file: string;
  readonly expected_sha256: string;
}

/** `ProductAction` of src/product/types.rs: every mutation the window can ask for, as a job. */
export type ProductAction =
  | { readonly action: 'refresh' }
  /** `ProductAction::DownloadAppUpdate`: the newer version of the app, checked and not installed (`appUpdate.ts`). */
  | { readonly action: 'download_app_update' }
  | { readonly action: 'find_install_plan'; readonly backend: string; readonly variant: string | null }
  /** `ProductAction::SearchModels`: the hub's GGUF repositories for a query; the job's `result` is `SearchHitsSchema`. */
  | { readonly action: 'search_models'; readonly query: string }
  /**
   * `ProductAction::DownloadModel`: one verified GGUF file into the models folder; the job's `result` is
   * `DownloadResultSchema`. With `add` (a flow that told the person the file would be added) the library
   * also adds the row once the file is in place, through the catalog the job is pinned to; without it the
   * catalog is never written.
   */
  | {
      readonly action: 'download_model';
      readonly repo: string;
      readonly file: string;
      readonly expected_sha256: string;
      readonly add?: DownloadAdd;
      /** The other files of a split model, fetched before `file` by the same job. */
      readonly parts?: readonly DownloadPart[];
    }
  /** `ProductAction::DiscardDownload`: deletes the partial an interrupted `download_model` left in staging. */
  | { readonly action: 'discard_download'; readonly repo: string; readonly file: string; readonly expected_sha256: string }
  | { readonly action: 'sample_inference'; readonly model: string; readonly prompt: string }
  | { readonly action: 'preflight'; readonly model: string | null; readonly strict: boolean }
  | { readonly action: 'save_catalog'; readonly toml: string }
  | { readonly action: 'save_settings'; readonly settings: JsonValue }
  | { readonly action: 'save_preset'; readonly name: string; readonly args: readonly string[] }
  | { readonly action: 'register_model'; readonly draft: ModelDraft }
  | { readonly action: 'register_backend_model'; readonly draft: ModelDraft; readonly reviewed_shards?: readonly string[] }
  | { readonly action: 'edit_model'; readonly key: string; readonly fields: JsonValue }
  /**
   * `ProductAction::ApplyProfileEdits`: typed knob edits applied through the catalog's
   * own lift, writing the catalog the service is bound to. `edits` are the pairs `preview.ts`
   * stages. A schema-1 catalog answers with the refusal naming `ib migrate`; nothing is
   * half-applied. `key` is the row's catalog key, never an alias. `catalog_revision` is the
   * `catalog_revision` of the preview the person confirmed: the core refuses the apply when the
   * catalog is another text by then, and a caller that sends none is held to no preview. The
   * model-detail screen's switch-over from `edit_model` is a later task.
   */
  | {
      readonly action: 'apply_profile_edits';
      readonly key: string;
      readonly edits: readonly KnobEdit[];
      readonly catalog_revision?: string;
    }
  /**
   * `ProductAction::SetModelEngine` (UI8): move the row `key` onto the registered runtime
   * `runtime` (an id of the snapshot's `runtimes`). The service writes only the row's
   * `backend_kind` and `backend_runtime`, refuses an unknown row or runtime, a runtime whose
   * program is gone, a kind that cannot read the row's file, and a row the user catalog
   * redefines. The speed history and the saved conversations stay under the old engine's
   * profile; the new engine starts fresh.
   */
  | { readonly action: 'set_model_engine'; readonly key: string; readonly runtime: string }
  /**
   * `ProductAction::MoveModels` (EN5): move **every** model row that runs on the runtime `from` onto
   * the registered runtime `to`, in one edit of the catalog. The per-row refusals of
   * `set_model_engine` keep that row where it is and name it (`kept`: the row and a code,
   * `cannot_read` or `shadowed`); the others move. The job's `result` names `moved`, `kept` and
   * `running` (a running model changes at its next start; nothing is stopped). A `to` that is
   * unknown or has lost its program, a `from` nothing runs on and a move where no row can go fail
   * the job with an `error_code` (`models_kept` carries the `kept` list, `no_models`, `same_runtime`).
   */
  | { readonly action: 'move_models'; readonly from: string; readonly to: string }
  /**
   * `ProductAction::SetVision`: switch images on or off for the row `key`, for every engine that can read
   * them. "On" fetches what is missing (the picture reader) and writes the row; "off" writes the row and
   * nothing else. `file` is a reader the person chose after a `no_projector_found` refusal. The caller
   * restarts the model once; this action stops and starts nothing. The job's `result` is
   * `{ model, vision: 'on' | 'off', changed }`; a refusal carries `error_code` (`no_projector_found`,
   * `vision_encoder_missing`, `vision_engine_too_old`, `vision_no_switch`).
   */
  | { readonly action: 'set_vision'; readonly key: string; readonly on: boolean; readonly file?: string }
  | { readonly action: 'set_default_model'; readonly key: string }
  | { readonly action: 'remove_model'; readonly key: string; readonly delete_artifact: boolean }
  /**
   * `ProductAction::ArchiveModel` (the model card archive): the card stays as a reference and the
   * row's files go. The service refuses an unknown key, the catalog's default and fallback, the
   * model that runs and a row that is archived already; a file another live card uses **stays**, and
   * the job's result names the cards that use it. `source` is the origin the person confirmed in the
   * dialog, written as `[models.source]`; `null` writes no origin, and the card then comes back only
   * through "Choose file…".
   */
  | { readonly action: 'archive_model'; readonly key: string; readonly source: ArchiveSource | null }
  /**
   * `ProductAction::ArchiveModels`: the bulk form, for rows whose artifact is **already gone** (the
   * diagnostics' "Archive all N"). One write, nothing deleted. A row whose artifact is present is
   * refused — its files belong in the dialog of one card.
   */
  | { readonly action: 'archive_models'; readonly keys: readonly string[] }
  /**
   * `ProductAction::UnarchiveModel`: the files are there again (a download finished, or the person
   * chose a file), so the row is a model once more. Its recorded origin stays.
   */
  | { readonly action: 'unarchive_model'; readonly key: string }
  /** `ProductAction::SetRole`: one role of the **user** catalog; `roles.ts` builds it. */
  | {
      readonly action: 'set_role';
      readonly name: string;
      readonly model: string;
      readonly mode: string | null;
    }
  /** `ProductAction::ClearRole`: one role name of the user catalog. */
  | { readonly action: 'clear_role'; readonly name: string }
  | { readonly action: 'adopt_runtime'; readonly registration: RuntimeRegistration }
  /**
   * `ProductAction::InstallRuntime`: `runtime` is the registration the install updates (the build the
   * person asked from), or `null` for an engine that is not there, which is installed under the plan's own id.
   */
  | { readonly action: 'install_runtime'; readonly plan: InstallPlan; readonly runtime: string | null }
  | { readonly action: 'rollback_runtime'; readonly id: string }
  | { readonly action: 'remove_runtime'; readonly id: string; readonly delete_files: boolean }
  | { readonly action: 'store_credential'; readonly name: string; readonly value: string }
  | { readonly action: 'remove_credential'; readonly name: string }
  | { readonly action: 'set_autostart'; readonly enabled: boolean }
  | { readonly action: 'export_catalog'; readonly destination: string }
  /** `ProductAction::ExportDiagnostics`: one archive; `diagnostics.ts` builds the action. */
  | {
      readonly action: 'export_diagnostics';
      readonly destination: string;
      readonly include_request_history: boolean;
      readonly include_logs: boolean;
    }
  | { readonly action: 'control'; readonly command: ControlAction };

/** What the shell pushes to the window. The window never polls. */
export type IbEvent =
  | { readonly kind: 'dashboard'; readonly dashboard: DashboardUpdate }
  | { readonly kind: 'product'; readonly snapshot: ProductSnapshot }
  /** The jobs alone, while one runs and nothing else of the product moved. */
  | { readonly kind: 'product-jobs'; readonly jobs: readonly JobSnapshot[] }
  | { readonly kind: 'connection'; readonly state: ConnectionState }
  | { readonly kind: 'window'; readonly state: WindowState }
  | { readonly kind: 'notice'; readonly notice: Notice }
  /** The seconds a quit has run, and whether it has a model's memory to save (absent: a shell that does not say). */
  | { readonly kind: 'quit-progress'; readonly elapsedS: number; readonly savesState?: boolean }
  /** The tray's Quit would end a setup that runs: the window asks first. The model and the bytes it has so far. */
  | { readonly kind: 'quit-ask'; readonly label: string; readonly downloadedBytes: number; readonly totalBytes: number | null }
  /** A payload that does not parse. Carries where it came from and which keys, never a value. */
  | { readonly kind: 'invalid'; readonly source: string; readonly detail: string };
