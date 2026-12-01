// A native Basalt pack has one engine, even when opened from an ordinary Hub search.
import { releaseChoices, type ReleaseChoice } from './releaseModels';

export function basaltPackRelease(repo: string | undefined, file: string | null, engine: string | null, os: string | undefined): ReleaseChoice | null {
  if (repo === undefined || !file?.endsWith('.basalt') || (engine !== null && engine !== 'basalt')) return null;
  const repository = repo.toLowerCase();
  return releaseChoices(os, 'basalt').find((choice) => choice.repo.toLowerCase() === repository && choice.file === file) ?? null;
}
