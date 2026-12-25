// The rows of the catalog as the Models screen lists them: each served row with the fit the daemon
// judged for it on this machine, the state the live-model card already says about it, and the
// download that is bringing its weights. Pure, so that a test can run it over every scenario file.
// Nothing here has words: the screen puts a catalog key or a glyph to each of these.
import type { Dashboard, JobSnapshot, ModelRow as CatalogRow, ProductSnapshot } from '../../api';
import { borrowerHoldsGpu, setupPending, type LiveKind, type LiveState } from '../../app/liveState';
import type { GlyphName } from '../../components/state/glyphs';
import type { MessageKey } from '../../i18n';
import { defaultName, shownKey } from '../../lib/defaultModel';
import { cardFaultOf, faultWaysIn, type FaultWay } from './fault';
import { fitOf, type Fit, type Machine } from './fit';
import type { PairSpeed, PickBasisId } from '../../api/pairs';
import { pairOfRow } from '../recipes/pairRows';
import { upgradeOf, type Upgrade } from '../recipes/UpgradeAction';

/** The recommendation's speed of a row's model, and what it rests on: what the card says until this PC has measured enough. */
export interface Reference {
  readonly speed: PairSpeed;
  readonly basis: PickBasisId;
}

/** A running download of a row's weights, with how far it is. */
export interface Download {
  readonly job: JobSnapshot;
  /** 0 to 100, or `null` while the size is not known. */
  readonly percent: number | null;
}

/** The state of the model the app is about, on its own row. */
export interface LiveBadge {
  readonly kind: LiveKind;
  readonly glyph: GlyphName;
  readonly label: MessageKey;
}

/** The kinds of live state that belong to a model (the others are about the service). */
const MODEL_KINDS: readonly LiveKind[] = ['ready', 'loading', 'restoring', 'sleeping', 'lent', 'failed'];

/** The groups of the filter: a downloading model is in neither, as it is neither ready nor stuck. An
 *  archived model is in none of the three: its card is in the Archive filter and in no other list. */
export type Group = 'ready' | 'attention' | 'other' | 'archived';

export interface ModelItem {
  readonly key: string;
  readonly name: string;
  /** The repository, or the file when the row names none. */
  readonly repo: string;
  readonly row: CatalogRow;
  readonly fit: Fit;
  readonly live: LiveBadge | null;
  /** The approval sidecar runs this model (its own small server, beside the main one). */
  readonly approval: boolean;
  /** The catalog's default model: what a start loads when nothing else is remembered. */
  readonly isDefault: boolean;
  /**
   * The row is archived (`availability: 'archived'`): its card is kept as a reference and its
   * model's data was deleted. Its card leaves the normal list, is drawn muted, and offers "Download
   * again", "Choose file…" and "Delete card" (`archive.ts`).
   */
  readonly archived: boolean;
  readonly download: Download | null;
  /**
   * The date this row's file arrived on the PC, in Unix milliseconds, read of the catalog row by
   * the product service; `null` when the file is not here or has no readable time. The two date
   * orders of the sort menu read it, and put a `null` last.
   */
  readonly addedMs: number | null;
  readonly glyph: GlyphName;
  readonly group: Group;
  /** What a search reads, lower case. */
  readonly haystack: string;
  /** The recommendation's speed of this model, `null` when it names none (`pairOfRow`). */
  readonly reference?: Reference | null;
  /** What its setup would still add (Swift's draft layers), `null` when nothing (`upgradeOf`). */
  readonly upgrade?: Upgrade | null;
  /**
   * The ways out a card that cannot start as it is set up offers, with its removal (`faultWaysIn`):
   * the card's sentence names these and no other. Empty, or absent, for a card with no fault.
   */
  readonly faultWays?: readonly FaultWay[];
}

/**
 * What the list of models is worked out of: the served rows and status, and the card they were
 * judged against. `gpu` is read for its total memory alone, when no card is served (`machineOf`); the
 * dashboard has more of it, and the screen hands over the figure so that it renders for that and not
 * for every other figure of the board.
 */
export interface ServedModels extends Pick<Dashboard, 'status' | 'models' | 'fit_machine'> {
  readonly gpu?: { readonly memory_total_mib: number | null } | null;
}

/**
 * The card and the memory the machine reports. The card is the one the daemon judged the list
 * against (`fit_machine`, served with every poll beside `gpu`, so it is current while the list is
 * held back); a daemon that serves none leaves the dashboard's own reading, then the hardware probe.
 * The memory is the probe's: the daemon publishes none.
 */
export function machineOf(dashboard: Pick<ServedModels, 'fit_machine' | 'gpu'>, product: ProductSnapshot | null): Machine {
  const served = dashboard.fit_machine;
  return {
    gpuMib: served?.gpu_total_mib ?? dashboard.gpu?.memory_total_mib ?? product?.hardware.gpu[0]?.memory_mib ?? null,
    budgetMib: served?.gpu_budget_mib ?? null,
    ramBytes: product?.hardware.memory_bytes ?? null,
  };
}

const RUNNING: readonly JobSnapshot['status'][] = ['queued', 'running'];

/**
 * The download of `row`'s weights. A job carries a label and no model key, so the row is found by
 * the repository the label names, or by ending in the row's name; only a row whose file is not
 * here can be waiting for one.
 */
export function downloadOf(row: CatalogRow, jobs: readonly JobSnapshot[]): Download | null {
  if (row.artifact_available) return null;
  const repo = row.model_ref ?? '';
  const name = row.display_name;
  // two files of one repository are two rows: a download that names a file is the row's of that file
  const leaf = row.file.split(/[\\/]/).pop() ?? '';
  const ofRow = (label: string): boolean => label.includes(repo) && (leaf === '' || !label.includes('.gguf') || label.includes(leaf));
  const job = jobs.find(
    (candidate) =>
      candidate.stage === 'downloading' &&
      RUNNING.includes(candidate.status) &&
      ((repo !== '' && ofRow(candidate.label)) || (name !== '' && candidate.label.endsWith(name))),
  );
  if (job === undefined) return null;
  const percent = job.progress === null ? null : Math.min(100, Math.max(0, Math.round(job.progress * 100)));
  return { job, percent };
}

/**
 * The state the app has on the row of `key`, or `null` when the row is not the model the state is
 * about. While a borrower holds the card and none of the daemon's own models is loaded, no row is:
 * `live.model` is only the model last requested (a stale record), and that row reads as what it is,
 * a model that is not loaded — never "lent", "paused" or "running". A model that was loaded when the
 * lease began (`lent.modelLoaded`) keeps the lent wording on its row.
 */
function badgeOf(live: LiveState, key: string): LiveBadge | null {
  if (borrowerHoldsGpu(live) || live.model?.key !== key || !MODEL_KINDS.includes(live.kind)) return null;
  return { kind: live.kind, glyph: live.glyph, label: live.label };
}

function glyphOf(fit: Fit, badge: LiveBadge | null, download: Download | null, archived: boolean): GlyphName {
  if (badge !== null) return badge.glyph;
  if (download !== null) return 'dl';
  // An archived card is not a model this PC can start: the dashed "nothing here" glyph, muted.
  if (archived) return 'none';
  return fit.kind === 'not-here' || fit.kind === 'damaged' ? 'none' : 'stopped';
}

function groupOf(fit: Fit, badge: LiveBadge | null, download: Download | null, available: boolean, archived: boolean): Group {
  // The archived card is in no group of the normal list: the Archive filter holds it, alone.
  if (archived) return 'archived';
  if (download !== null) return 'other';
  if (badge?.kind === 'failed') return 'attention';
  if (fit.kind === 'engine-missing' || fit.kind === 'too-big' || fit.kind === 'not-here' || fit.kind === 'damaged') return 'attention';
  return available || badge !== null ? 'ready' : 'other';
}

function haystackOf(row: CatalogRow): string {
  return [row.key, row.display_name, row.alias, row.model_ref ?? '', row.file].join('\n').toLowerCase();
}

/** The date each catalog row's file arrived, by key: the product service read it of the file. */
function datesOf(product: ProductSnapshot | null): ReadonlyMap<string, number> {
  const dates = new Map<string, number>();
  for (const row of product?.catalog.models ?? []) {
    if (row.artifact_modified_ms !== null) dates.set(row.key, row.artifact_modified_ms);
  }
  return dates;
}

/** What is wrong with each catalog row's model file, by key: the product service read the file. */
function faultsOf(product: ProductSnapshot | null): ReadonlyMap<string, { readonly code: string; readonly detail: unknown; readonly backend: string }> {
  const faults = new Map<string, { readonly code: string; readonly detail: unknown; readonly backend: string }>();
  for (const row of product?.catalog.models ?? []) {
    if (row.file_fault !== null) faults.set(row.key, { code: row.file_fault, detail: row.fault_detail, backend: row.backend });
  }
  return faults;
}

function referenceOf(pair: { readonly speed: PairSpeed | null; readonly basis: PickBasisId } | null): Reference | null {
  if (pair?.speed == null || pair.speed.kind === 'unknown') return null;
  return { speed: pair.speed, basis: pair.basis };
}

/**
 * One item per served row, in the catalog's order. While the setup is pending (no catalog, or one
 * without models) there is none: the daemon refuses a catalog without models and keeps serving the
 * rows it had, so after the last model was removed the list still showed it.
 */
export function buildItems(input: {
  readonly dashboard: ServedModels;
  readonly product: ProductSnapshot | null;
  readonly live: LiveState;
}): readonly ModelItem[] {
  const { dashboard, product, live } = input;
  if (setupPending(product)) return [];
  const machine = machineOf(dashboard, product);
  const jobs = product?.jobs ?? [];
  const dates = datesOf(product);
  const faults = faultsOf(product);
  const approval = dashboard.status.approval;
  // the saved catalog first: it is current as soon as a write ends, the daemon's own reading a poll later
  const lists = product?.pairs.lists ?? [];
  const defaultKey = shownKey(defaultName(product?.catalog.settings ?? null, dashboard.models.default_model), dashboard.models.models);
  return dashboard.models.models.map((row) => {
    const download = downloadOf(row, jobs);
    const fault = faults.get(row.key);
    const fit = fitOf(row, machine, download !== null, fault?.code ?? null, fault?.detail ?? null);
    const cardFault = fault === undefined ? null : cardFaultOf(fault.code, fault.detail);
    const badge = badgeOf(live, row.key);
    const archived = row.availability === 'archived';
    return {
      key: row.key,
      name: row.display_name === '' ? row.key : row.display_name,
      repo: row.model_ref ?? row.file,
      row,
      fit,
      live: badge,
      approval: approval.state === 'running' && approval.model === row.key,
      isDefault: row.key === defaultKey,
      archived,
      download,
      addedMs: dates.get(row.key) ?? null,
      glyph: glyphOf(fit, badge, download, archived),
      group: groupOf(fit, badge, download, row.available, archived),
      haystack: haystackOf(row),
      reference: referenceOf(pairOfRow(lists, row)),
      upgrade: upgradeOf(lists, row),
      faultWays: fault === undefined || cardFault === null ? [] : faultWaysIn(cardFault, product, fault.backend, true),
    };
  });
}
