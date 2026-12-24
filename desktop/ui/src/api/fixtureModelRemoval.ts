// Taking a model out of the catalog, in the fixture build: the `remove_model` action of the product
// service. The entry leaves the served list (and the saved catalog the product snapshot holds); the
// default moves to the first model that is left, as the catalog's own `remove_model` does it. The
// file is a file of the invented machine, so asking to delete it changes nothing the page could see
// besides the job's result. Fixture-only (nothing here is in the production bundle).
import { withoutDefault } from './fixtureDefaults';
import type { Dashboard, JobId, JobSnapshot, ModelRow, ProductAction, ProductSnapshot } from './types';

/** What the removal needs of the fixture. */
export interface RemovalHost {
  /** The keys the served list holds now. */
  listed(): readonly string[];
  /** Takes the row out of the served list and shows the list again. */
  remove(key: string): void;
  /** The product snapshot, and a setter that also tells the page. */
  product(): ProductSnapshot;
  setProduct(next: ProductSnapshot): void;
  /** The scripted refusal's words (`refuseNext`), once; a scripted rejection throws. */
  refusal(): string | null;
  newJob(label: string, status: JobSnapshot['status'], outcome?: { result?: unknown; error?: string }): JobSnapshot;
}

/** `dashboard` without the rows whose keys are in `removed`; the default is the first row left when its own went, and their roles went with them. */
export function withoutRemoved(dashboard: Dashboard, removed: ReadonlySet<string>): Dashboard {
  if (removed.size === 0) return dashboard;
  const kept = dashboard.models.models.filter((row: ModelRow) => !removed.has(row.key));
  if (kept.length === dashboard.models.models.length) return dashboard;
  const defaultModel = removed.has(dashboard.models.default_model) ? (kept[0]?.key ?? '') : dashboard.models.default_model;
  const roles = Object.fromEntries(Object.entries(dashboard.models.roles).filter(([, role]) => !removed.has(role.model)));
  return { ...dashboard, models: { ...dashboard.models, models: kept, default_model: defaultModel, roles } };
}

function remove(host: RemovalHost, key: string, deleteArtifact: boolean): JobId {
  const label = 'remove_model';
  const refused = host.refusal();
  if (refused !== null) return host.newJob(label, 'failed', { error: refused }).id;
  if (!host.listed().includes(key)) return host.newJob(label, 'failed', { error: `model \`${key}\` is not registered` }).id;
  const product = host.product();
  const left = product.catalog.models.filter((row) => row.key !== key);
  // The daemon refuses a catalog without models and keeps serving the rows it had: the last row
  // stays in the served list, and only the saved catalog says it is gone.
  const last = product.catalog.models.length > 0 && left.length === 0;
  if (!last) host.remove(key);
  host.setProduct({
    ...product,
    catalog: { ...product.catalog, models: left, configured: last ? false : product.catalog.configured, settings: withoutDefault(product.catalog.settings, key, left.map((row) => row.key)) },
  });
  return host.newJob(label, 'succeeded', { result: { removed: key, artifact_deleted: deleteArtifact } }).id;
}

/** The job of `action` when it is a removal, else `null` (and nothing is touched). */
export function playRemovalAction(host: RemovalHost, action: ProductAction): JobId | null {
  return action.action === 'remove_model' ? remove(host, action.key, action.delete_artifact) : null;
}
