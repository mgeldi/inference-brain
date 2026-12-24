// What Hugging Face found, set against the engines of this PC: a repository an installed engine
// reads comes first, then one an engine that can be installed reads, then the rest (a format whose
// engine does not run here, not a chat model, files that could not be read). Inside each the hub's
// own order stands. Pure and without words.
import type { ProductSnapshot } from '../../../api';
import type { RepoHit } from '../../../api/huggingface';
import { engineAccess, type BlockedAccess } from '../../engines/engineAccess';
import { modelFiles, readersOf, repoFit } from '../../huggingface/model';

export interface BlockedEngine {
  readonly backend: string;
  readonly access: BlockedAccess;
}

/** The engines that read what a repository publishes, installed or not. */
function enginesOf(repo: RepoHit, product: ProductSnapshot): readonly string[] {
  if (repo.model_folder !== null) return [repo.model_folder.engine];
  const engines = product.support.map(({ backend }) => ({ id: backend, backend }));
  return [...new Set(modelFiles(repo).flatMap((file) => readersOf(file.path, engines, product.support).map((reader) => reader.backend)))];
}

/** The engine that keeps `repo` from being used here: set only when no engine that reads it runs on this PC. */
export function blockedEngine(repo: RepoHit, product: ProductSnapshot): BlockedEngine | null {
  let blocked: BlockedEngine | null = null;
  for (const backend of enginesOf(repo, product)) {
    const access = engineAccess(product, backend);
    if (access.state !== 'blocked') return null;
    blocked ??= { backend, access };
  }
  return blocked;
}

function groupOf(repo: RepoHit, product: ProductSnapshot): number {
  if (repo.task !== null) return 2;
  const states = enginesOf(repo, product).map((backend) => engineAccess(product, backend).state);
  return states.includes('installed') ? 0 : states.includes('installable') ? 1 : 2;
}

export interface HitFilter {
  readonly engine: string | null;
  readonly fitsOnly: boolean;
  readonly gpuGb: number | null;
  readonly ramGb: number | null;
}

const DOES_NOT_FIT: ReadonlySet<string> = new Set(['none', 'unsupported', 'folderNo', 'folderUnlikely']);

export function orderedHits(repos: readonly RepoHit[], product: ProductSnapshot, filter: HitFilter): readonly RepoHit[] {
  return repos
    .filter((repo) => filter.engine === null || enginesOf(repo, product).includes(filter.engine))
    .filter((repo) => !filter.fitsOnly || !DOES_NOT_FIT.has(repoFit(repo, filter.gpuGb, filter.ramGb).kind))
    .map((repo) => ({ repo, group: groupOf(repo, product) }))
    .sort((left, right) => left.group - right.group)
    .map(({ repo }) => repo);
}
