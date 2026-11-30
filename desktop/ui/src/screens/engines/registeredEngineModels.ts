// The product owns the registered model files; the dashboard includes user-catalog rows and
// reports when a model was archived or its file disappeared.
import type { ModelRow, ProductSnapshot } from '../../api';
import { isHere } from '../recipes/pairRows';
import type { BackendCatalogEntry } from './backendCatalog';

export interface RegisteredEngineModel {
  readonly key: string;
  readonly name: string;
  readonly backend: string;
  readonly artifact: string;
  readonly quant: string;
  readonly repo: string | null;
  readonly sourceFiles: readonly string[];
  readonly status: 'added' | 'archived' | 'unavailable';
  readonly local: boolean;
}

const absolute = (path: string): boolean => /^(?:\/|[a-z]:[\\/]|\\\\)/i.test(path);

export function registeredModels(product: ProductSnapshot | null, served: readonly ModelRow[]): RegisteredEngineModel[] {
  const runtimeKind = new Map(product?.runtimes.map((runtime) => [runtime.id, runtime.backend]));
  const found = new Map<string, RegisteredEngineModel>();
  for (const row of product?.catalog.models ?? []) {
    found.set(row.key, {
      key: row.key, name: row.display_name || row.key, backend: runtimeKind.get(row.runtime_id) ?? row.backend,
      artifact: row.artifact, quant: typeof row.fields.quant === 'string' ? row.fields.quant : '', repo: row.model_ref, sourceFiles: [],
      status: row.available ? 'added' : 'unavailable', local: row.available && absolute(row.artifact),
    });
  }
  for (const row of served) {
    const stored = found.get(row.key);
    // A user-catalog override with the same key can point at a different artifact.
    const same = stored !== undefined && (stored.artifact === row.file || (!absolute(row.file) && stored.artifact.replaceAll('\\', '/').endsWith('/' + row.file.replaceAll('\\', '/'))));
    const artifact = same ? stored.artifact : row.file;
    const archived = row.availability === 'archived';
    const local = row.artifact_available || (same && stored.local && row.available);
    found.set(row.key, {
      key: row.key, name: row.display_name || (stored?.name ?? row.key),
      backend: row.backend_kind || (runtimeKind.get(row.backend_runtime) ?? stored?.backend ?? row.backend),
      artifact, quant: row.quant || (stored?.quant ?? ''), repo: row.source?.repo ?? row.model_ref ?? (same ? stored.repo : null),
      sourceFiles: row.source?.files ?? [],
      status: archived ? 'archived' : row.available || row.availability === 'remote' ? 'added' : 'unavailable',
      local: local && !archived && absolute(artifact),
    });
  }
  return [...found.values()];
}

/** A reference (or complete model folder) names one repository. Quantized files also need
 * the exact file or its recorded download source; a sibling quant can still be added. */
export function registeredFile(row: RegisteredEngineModel, entry: BackendCatalogEntry): boolean {
  const { repo, file } = entry.target;
  if (entry.route === 'vllm' || entry.route === 'folder') return row.repo === repo;
  if (row.repo === repo && row.sourceFiles.includes(file)) return true;
  return isHere({ already_here: null, repo, file }, [{ file: row.artifact, model_ref: row.repo }]);
}
