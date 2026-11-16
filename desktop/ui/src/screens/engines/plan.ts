// What a looked-up install plan says: parsed once from the job's result (the one parse), and its
// source read for the words that name where the download comes from. The plan itself goes back to
// `install_runtime` unchanged.
import type { InstallPlan, JobSnapshot } from '../../api';
import { InstallPlanSchema } from '../../api/engines';
import { hostOf } from './words';

/** The plan a `find_install_plan` job found, or `null` for a job that found none. */
export function planOf(job: JobSnapshot): InstallPlan | null {
  const parsed = InstallPlanSchema.safeParse(job.result);
  return parsed.success ? parsed.data : null;
}

export type PlanSource =
  /** A verified archive from a host, or several that end in one tree (Strata's Control bundle and its engine). */
  | { readonly kind: 'download'; readonly host: string | null }
  /** Pinned source archives from a host, compiled on this PC with the PC's own tools (`source_build`). */
  | { readonly kind: 'build'; readonly host: string | null }
  /** Pinned packages from the Python package index, into an isolated environment. */
  | { readonly kind: 'python'; readonly packages: readonly string[] }
  | { readonly kind: 'unknown' };

function isRecord(value: unknown): value is Readonly<Record<string, unknown>> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/** The archives a plan of `kind: "archives"` or `"source_build"` downloads, in order, each with the address and the size the release states. */
export function archivesOf(plan: InstallPlan): readonly { readonly url: string; readonly bytes: number | null }[] {
  const { source } = plan;
  if (!isRecord(source) || (source.kind !== 'archives' && source.kind !== 'source_build') || !Array.isArray(source.parts)) return [];
  return source.parts.flatMap((part: unknown) =>
    isRecord(part) && typeof part.url === 'string' ? [{ url: part.url, bytes: typeof part.bytes === 'number' ? part.bytes : null }] : [],
  );
}

/** The hosts of the archives, each once, in order: the download contacts exactly these. */
function hostsOf(plan: InstallPlan): string {
  const hosts = archivesOf(plan).flatMap((part) => hostOf(part.url) ?? []);
  return [...new Set(hosts)].join(', ');
}

export function sourceOf(plan: InstallPlan): PlanSource {
  const { source } = plan;
  if (!isRecord(source)) return { kind: 'unknown' };
  if (source.kind === 'archive' && typeof source.url === 'string') return { kind: 'download', host: hostOf(source.url) };
  if (source.kind === 'archives') {
    const hosts = hostsOf(plan);
    return hosts === '' ? { kind: 'unknown' } : { kind: 'download', host: hosts };
  }
  if (source.kind === 'source_build') {
    const hosts = hostsOf(plan);
    return hosts === '' ? { kind: 'unknown' } : { kind: 'build', host: hosts };
  }
  if (source.kind === 'python_environment' && Array.isArray(source.packages)) {
    return { kind: 'python', packages: source.packages.filter((entry): entry is string => typeof entry === 'string') };
  }
  return { kind: 'unknown' };
}

/**
 * The sentence under the toast of a cancelled install. A download keeps its bytes and the next try continues
 * where it stopped; a build from source keeps nothing, because a part that verified left the download cache
 * when it was unpacked, and what was compiled was removed with the staging folder.
 */
export function cancelledBody(plan: InstallPlan): 'engines.toast.installCancelledBody' | 'engines.toast.installCancelledBuildBody' {
  return sourceOf(plan).kind === 'build' ? 'engines.toast.installCancelledBuildBody' : 'engines.toast.installCancelledBody';
}
