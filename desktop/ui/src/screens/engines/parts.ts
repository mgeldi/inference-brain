// How far an install of several archives has got. The daemon reports each archive's download on its
// own: its fraction and its bytes start again at 0 for the next one, and the totals of the finished
// one stay on the job through the checksum and the unpacking. So the window adds up the sizes the
// plan states and finds the archive the job is in by its total, and shows one honest figure for the
// whole install instead of a bar that fills twice.
import type { InstallPlan, JobSnapshot } from '../../api';
import { archivesOf } from './plan';

/** The bar is not full until the install is: the checks and the publishing come after the last byte. */
const MOST = 0.99;

/** The sizes the plan states for its archives, in order; empty unless it has several and every one states its size. */
export function partSizes(plan: InstallPlan): readonly number[] {
  const sizes = archivesOf(plan).map((part) => part.bytes);
  return sizes.length > 1 && sizes.every((size): size is number => size !== null && size > 0) ? sizes : [];
}

function sum(sizes: readonly number[]): number {
  return sizes.reduce((total, size) => total + size, 0);
}

/**
 * `job` with the figures of the whole install of archives of `sizes`: the bytes done of all of them, the
 * total of all of them and the fraction between. A job that does not say which archive it is in (no total
 * yet, or one the plan does not know) is returned as it is.
 */
export function overallOf(job: JobSnapshot, sizes: readonly number[]): JobSnapshot {
  if (sizes.length < 2 || job.total_bytes === null) return job;
  const index = sizes.indexOf(job.total_bytes);
  if (index < 0) return job;
  const total = sum(sizes);
  const into = job.stage === 'downloading' ? Math.min(job.downloaded_bytes, job.total_bytes) : job.total_bytes;
  const done = sum(sizes.slice(0, index)) + into;
  return { ...job, downloaded_bytes: done, total_bytes: total, progress: Math.min(done / total, MOST) };
}
