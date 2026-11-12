// What the app shell asks of the jobs and rows without loading a screen's modules: the setup that is
// under way (a Quit would end it) and a row whose engine is missing (a refused start's toast). Kept out
// of the wizard's and the Models screen's modules so that the initial bundle stays within its budget.
import type { JobSnapshot, ModelRow } from '../api';
import type { SetupProgress } from '../api/pairs';

/** The one-button setup that is under way, when one is: the driver job, queued or running. */
export function setupUnderway(jobs: readonly JobSnapshot[]): (JobSnapshot & { readonly setup: SetupProgress }) | null {
  for (const job of jobs) {
    if (job.setup !== null && (job.status === 'queued' || job.status === 'running')) return { ...job, setup: job.setup };
  }
  return null;
}

/** The row's engine is not on this PC (its program is gone or was never installed), as the daemon serves the row. */
export function engineMissing(row: Pick<ModelRow, 'availability' | 'backend_executable'>): boolean {
  return row.availability === 'backend-missing' || !row.backend_executable;
}
