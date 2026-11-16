// What the app shell asks of the jobs and rows without loading a screen's modules: the setup that is
// under way (a Quit would end it) and a row whose engine is missing (a refused start's toast). Kept out
// of the wizard's and the Models screen's modules so that the initial bundle stays within its budget.
import type { JobSnapshot, ModelRow } from '../api';

/** The label of the job the setup of a model folder is: `Set up owner/name with edge0` (`start_folder_setup`). */
const FOLDER_SETUP_LABEL = /^Set up (\S+\/\S+) with (\S+)$/;

/** The repository and the engine a job's label names, when the job is the setup of a model folder (a pair's label has no slash). */
export function folderSetupOf(label: string): { readonly repo: string; readonly engine: string } | null {
  const match = FOLDER_SETUP_LABEL.exec(label.trim());
  const repo = match?.[1];
  const engine = match?.[2];
  return repo === undefined || engine === undefined ? null : { repo, engine };
}

/**
 * The one-button setup that is under way, when one is: its job, queued or running, and the name a person knows
 * it by. A setup of a model folder is under way from its first moment: while its plan step reads the hub the
 * job has no progress (`setup` is `null`), and its label names the repository.
 */
export function setupUnderway(jobs: readonly JobSnapshot[]): { readonly job: JobSnapshot; readonly name: string } | null {
  for (const job of jobs) {
    if (job.status !== 'queued' && job.status !== 'running') continue;
    if (job.setup !== null) return { job, name: job.setup.label };
    const folder = folderSetupOf(job.label);
    if (folder !== null) return { job, name: folder.repo.split('/').slice(1).join('/') };
  }
  return null;
}

/** The row's engine is not on this PC (its program is gone or was never installed), as the daemon serves the row. */
export function engineMissing(row: Pick<ModelRow, 'availability' | 'backend_executable'>): boolean {
  return row.availability === 'backend-missing' || !row.backend_executable;
}
