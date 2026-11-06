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
  /** Pinned packages from the Python package index, into an isolated environment. */
  | { readonly kind: 'python'; readonly packages: readonly string[] }
  | { readonly kind: 'unknown' };

function isRecord(value: unknown): value is Readonly<Record<string, unknown>> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/** The archives a plan of `kind: "archives"` downloads, in order, each with the address and the size the release states. */
export function archivesOf(plan: InstallPlan): readonly { readonly url: string; readonly bytes: number | null }[] {
  const { source } = plan;
  if (!isRecord(source) || source.kind !== 'archives' || !Array.isArray(source.parts)) return [];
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
  if (source.kind === 'python_environment' && Array.isArray(source.packages)) {
    return { kind: 'python', packages: source.packages.filter((entry): entry is string => typeof entry === 'string') };
  }
  return { kind: 'unknown' };
}
