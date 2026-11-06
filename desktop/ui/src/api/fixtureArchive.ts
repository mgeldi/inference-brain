// The model card archive, in the fixture build: the three actions of the product service
// (`src/product/service/archiving.rs`), played on the scenario's own rows. The card stays and the
// file goes, so the fixture moves the row's served state — `availability: 'archived'`, `available:
// false`, `artifact_available: false`, `archived_at` and `freed_bytes` — and refuses what the service
// refuses, in its words: an unknown key, the catalog's default and fallback, the model that runs, a
// row that is archived already, the bulk form on a row whose artifact is **present**, and an
// unarchive of a row whose file is not there. The bytes of the invented machine are not on a disk, so
// the delete changes nothing the page could see beside the row's own state. Fixture-only.
import type { ArchiveSource, Dashboard, JobId, JobSnapshot, ModelRow, ProductAction, ProductSnapshot } from './types';

/** The row's state as an archived card, and the source the archive confirmed. */
function asArchived(row: ModelRow, at: string, freed: number, source: ArchiveSource | null): ModelRow {
  return {
    ...row,
    availability: 'archived',
    available: false,
    artifact_available: false,
    archived_at: at,
    freed_bytes: freed,
    ...(source === null ? {} : { source: { repo: source.repo, revision: source.revision, files: [...source.files], sha256: [...source.sha256] } }),
  };
}

/** The row's state as a live model again: the archive table is off it, and its file is here. */
function asLive(row: ModelRow): ModelRow {
  return {
    ...row,
    availability: 'available',
    available: true,
    artifact_available: true,
    archived_at: null,
    freed_bytes: null,
    local_path: row.local_path ?? `~/models/${row.file}`,
  };
}

/** The words the service's `ArchiveError` answers with, for the refusal the fixture makes. */
const REFUSAL = {
  unknown: (key: string) => `model \`${key}\` is not in the catalog`,
  archived: (key: string) => `model \`${key}\` is archived already: its card is the archived state`,
  notArchived: (key: string) => `model \`${key}\` is not archived: there is no archive to take off it`,
  isDefault: (key: string) => `model \`${key}\` is the catalog's default model: an archived row starts nothing, so name another default first`,
  isFallback: (key: string) => `model \`${key}\` is the catalog's fallback model: an archived row starts nothing, so name another fallback first`,
  isRunning: (key: string) => `model \`${key}\` is the model the daemon runs: stop it before archiving its card`,
  there: (key: string, file: string) => `model \`${key}\` has its artifact at ${file}: archive it on its own, in the dialog that lists the files and their sizes`,
  gone: (key: string, file: string) => `model \`${key}\` cannot be unarchived: its artifact is not at ${file}`,
} as const;

/** What an archive plays on, in both documents the window reads. */
export interface ArchiveHost {
  dashboard(): Dashboard | null;
  show(dashboard: Dashboard): void;
  product(): ProductSnapshot;
  setProduct(product: ProductSnapshot): void;
  /** The scripted refusal's words (`refuseNext`), once; a caller that has none passes `null`. */
  refusal(): string | null;
  newJob(label: string, status: JobSnapshot['status'], outcome?: { result?: unknown; error?: string }): JobSnapshot;
}

/** The model the daemon runs, and the approval sidecar's own: the service's `active_model`. */
function running(dashboard: Dashboard | null): readonly string[] {
  if (dashboard === null) return [];
  const keys = [dashboard.status.model, dashboard.status.approval.model];
  return keys.filter((key): key is string => key !== null && key !== '');
}

/** The fallback model of the saved catalog, the second role an archive refuses. */
function fallbackOf(product: ProductSnapshot): string | null {
  const named = product.catalog.settings.fallback_model;
  return typeof named === 'string' && named.trim() !== '' ? named.trim() : null;
}

/** The row `key` of the served list, `null` when the catalog has none. */
function rowOf(dashboard: Dashboard | null, key: string): ModelRow | null {
  if (dashboard === null) return null;
  return dashboard.models.models.find((row) => row.key === key) ?? null;
}

/** A card's live users: the other rows that name the same file and are not archived (D1). */
function usersOf(dashboard: Dashboard, key: string, file: string): readonly string[] {
  if (file === '') return [];
  return dashboard.models.models.filter((row) => row.key !== key && row.availability !== 'archived' && row.file === file).map((row) => row.key);
}

/** The moment the archive stamps: the fixture's clock, as UTC RFC 3339 to the second. */
function stamp(now: number): string {
  return new Date(now).toISOString().slice(0, 19) + 'Z';
}

function refuse(host: ArchiveHost, label: string, words: string): JobId {
  return host.newJob(label, 'failed', { error: words }).id;
}

/** One row an archive may take: the service's refusals, in the service's words. */
function archivable(host: ArchiveHost, key: string): { readonly row: ModelRow } | string {
  const dashboard = host.dashboard();
  const row = rowOf(dashboard, key);
  if (row === null) return REFUSAL.unknown(key);
  if (row.availability === 'archived') return REFUSAL.archived(key);
  if (dashboard !== null && dashboard.models.default_model === key) return REFUSAL.isDefault(key);
  const named = fallbackOf(host.product());
  if (named !== null && named === key) return REFUSAL.isFallback(key);
  if (running(dashboard).includes(key)) return REFUSAL.isRunning(key);
  return { row };
}

/** `ArchiveModel`: the state is written first, then the files that stay nobody's go (D1). */
function archive(host: ArchiveHost, key: string, source: ArchiveSource | null, now: number): JobId {
  const label = 'archive_model';
  const scripted = host.refusal();
  if (scripted !== null) return refuse(host, label, scripted);
  const gate = archivable(host, key);
  if (typeof gate === 'string') return refuse(host, label, gate);
  const { row } = gate;
  const dashboard = host.dashboard();
  if (dashboard === null) return refuse(host, label, REFUSAL.unknown(key));
  const shared = usersOf(dashboard, key, row.file);
  const at = stamp(now);
  const deleted = row.artifact_available && shared.length === 0;
  const freed = deleted ? (row.artifact_bytes ?? 0) : 0;
  const kept = shared.length > 0 ? [{ path: row.file, bytes: row.artifact_bytes, kept: 'shared', cards: shared }] : [];
  const moved = asArchived(row, at, freed, source);
  host.show({ ...dashboard, models: { ...dashboard.models, models: dashboard.models.models.map((row) => (row.key === key ? moved : row)) } });
  host.setProduct(archivedProduct(host.product(), key, at, freed, source));
  return host
    .newJob(label, 'succeeded', {
      result: {
        archived: key,
        archived_at: at,
        freed_bytes: freed,
        artifact: row.file,
        deleted: deleted ? [{ path: row.file, bytes: row.artifact_bytes, kept: 'deleted', cards: null }] : [],
        kept,
        source,
      },
    })
    .id;
}

/** The product snapshot after an archive: the saved row says the same as the served one. */
function archivedProduct(product: ProductSnapshot, key: string, at: string, freed: number, source: ArchiveSource | null): ProductSnapshot {
  const models = product.catalog.models.map((row) =>
    row.key === key
      ? {
          ...row,
          available: false,
          artifact_modified_ms: null,
          fields: { ...row.fields, artifact_present: false, archive: { archived_at: at, freed_bytes: freed }, ...(source === null ? {} : { source }) },
        }
      : row,
  );
  return { ...product, catalog: { ...product.catalog, models } };
}

/** `ArchiveModels`: the rows whose artifact is already gone, in one write and deleting nothing. */
function archiveAll(host: ArchiveHost, keys: readonly string[], now: number): JobId {
  const label = 'archive_models';
  const scripted = host.refusal();
  if (scripted !== null) return refuse(host, label, scripted);
  const dashboard = host.dashboard();
  if (dashboard === null) return refuse(host, label, REFUSAL.unknown(keys[0] ?? ''));
  for (const key of keys) {
    const gate = archivable(host, key);
    if (typeof gate === 'string') return refuse(host, label, gate);
    if (gate.row.artifact_available) return refuse(host, label, REFUSAL.there(key, gate.row.file));
  }
  const at = stamp(now);
  const wanted = new Set(keys);
  host.show({ ...dashboard, models: { ...dashboard.models, models: dashboard.models.models.map((row) => (wanted.has(row.key) ? asArchived(row, at, 0, null) : row)) } });
  let product = host.product();
  for (const key of keys) product = archivedProduct(product, key, at, 0, null);
  host.setProduct(product);
  return host.newJob(label, 'succeeded', { result: { archived: keys, archived_at: at, freed_bytes: 0, deleted: [], kept: [] } }).id;
}

/** `UnarchiveModel`: the files are there again, so the card is a model once more. */
function unarchive(host: ArchiveHost, key: string): JobId {
  const label = 'unarchive_model';
  const scripted = host.refusal();
  if (scripted !== null) return refuse(host, label, scripted);
  const dashboard = host.dashboard();
  if (dashboard === null) return refuse(host, label, REFUSAL.unknown(key));
  const row = rowOf(dashboard, key);
  if (row === null) return refuse(host, label, REFUSAL.unknown(key));
  if (row.availability !== 'archived') return refuse(host, label, REFUSAL.notArchived(key));
  if (!present(host, row)) return refuse(host, label, REFUSAL.gone(key, row.file));
  host.show({ ...dashboard, models: { ...dashboard.models, models: dashboard.models.models.map((one) => (one.key === key ? asLive(one) : one)) } });
  host.setProduct(unarchivedProduct(host.product(), key));
  const source = row.source ?? null;
  return host.newJob(label, 'succeeded', { result: { unarchived: key, source } }).id;
}

/** Whether an archived row's file is on this PC again: a download that finished, a file that was chosen. */
function present(host: ArchiveHost, row: ModelRow): boolean {
  return host.product().catalog.models.some((model) => model.key === row.key && model.fields.artifact_present === true);
}

/** The product snapshot after an unarchive: the archive table is off the row, its origin stays. */
function unarchivedProduct(product: ProductSnapshot, key: string): ProductSnapshot {
  const models = product.catalog.models.map((row) => {
    if (row.key !== key) return row;
    // The archive table and the fixture's own marker go off the row; its recorded origin stays.
    const fields = Object.fromEntries(Object.entries(row.fields).filter(([name]) => name !== 'archive' && name !== 'artifact_present'));
    return { ...row, available: true, fields };
  });
  return { ...product, catalog: { ...product.catalog, models } };
}

/**
 * A finished download puts the file where the card names it: the archived row whose recorded source
 * names this repository and file has its artifact present again, and `UnarchiveModel` accepts it.
 */
export function markDownloaded(host: ArchiveHost, repo: string, file: string, bytes: number): void {
  const dashboard = host.dashboard();
  if (dashboard === null) return;
  const rows = dashboard.models.models.filter((row) => row.availability === 'archived' && row.source?.repo === repo && row.source.files.includes(file));
  if (rows.length === 0) return;
  const keys = new Set(rows.map((row) => row.key));
  host.show({
    ...dashboard,
    models: {
      ...dashboard.models,
      models: dashboard.models.models.map((row) => (keys.has(row.key) ? { ...row, artifact_available: true, artifact_bytes: bytes, local_path: row.local_path ?? `~/models/${row.file}` } : row)),
    },
  });
  const product = host.product();
  host.setProduct({
    ...product,
    catalog: {
      ...product.catalog,
      models: product.catalog.models.map((model) => (keys.has(model.key) ? { ...model, fields: { ...model.fields, artifact_present: true } } : model)),
    },
  });
}

/** The job of `action` when it is one of the three archive actions, else `null` (nothing is touched). */
export function playArchiveAction(host: ArchiveHost, action: ProductAction, now: number): JobId | null {
  if (action.action === 'archive_model') return archive(host, action.key, action.source, now);
  if (action.action === 'archive_models') return archiveAll(host, action.keys, now);
  if (action.action === 'unarchive_model') return unarchive(host, action.key);
  return null;
}
