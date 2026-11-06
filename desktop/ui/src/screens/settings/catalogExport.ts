// "Export the model list" of Settings → Diagnostics, as data: the name of the file the window gives the
// export, the action it sends, and the path the job says it wrote. Pure, so that a test can read all
// three without drawing the row.
import type { ProductAction } from '../../api/types';

/** The file name's stem; the daemon's own catalog is `inference-brain.models.toml`. */
export const CATALOG_PREFIX = 'inference-brain-models';

function two(value: number): string {
  return String(value).padStart(2, '0');
}

/** `inference-brain-models-20261031-141530.toml`: new every second, so the export never meets an old file (it refuses to overwrite one). */
export function catalogFileName(now: Date): string {
  const day = `${String(now.getFullYear())}${two(now.getMonth() + 1)}${two(now.getDate())}`;
  const time = `${two(now.getHours())}${two(now.getMinutes())}${two(now.getSeconds())}`;
  return `${CATALOG_PREFIX}-${day}-${time}.toml`;
}

/** `ProductAction::ExportCatalog`: the portable catalog, written to `destination`, which must not exist yet. */
export function exportCatalogAction(destination: string): ProductAction {
  return { action: 'export_catalog', destination };
}

/** Where the job says it wrote the file (`{ destination }`), else `fallback`: the path that was asked for. */
export function writtenPath(result: unknown, fallback: string): string {
  if (typeof result !== 'object' || result === null || !('destination' in result)) return fallback;
  const { destination } = result;
  return typeof destination === 'string' && destination !== '' ? destination : fallback;
}
