// The three "defaults" rows of Settings → General as data: which models the selects offer, which one
// is chosen now, and the action a choice sends. Pure, so that a test can read all of it without
// drawing a row. A choice is written through the same `save_settings` action as every other setting.
import type { ProductAction, ProductSnapshot } from '../../api/types';
import { keyOfName, type NamedModel } from '../../lib/defaultModel';
import type { SelectEntry } from '../../components/ui/Select';
import { KEYS, text } from './model';

/** The select's value for "None": a select item cannot have an empty value, and no model has this key. */
export const NONE = '__none__';

type Catalog = ProductSnapshot['catalog'];
type Row = Catalog['models'][number];

/** The rows as far as naming goes: the alias is a field of the catalog row, when it has one. */
export function namedModels(rows: readonly Row[]): readonly NamedModel[] {
  return rows.map((row) => ({ key: row.key, alias: typeof row.fields.alias === 'string' ? row.fields.alias : null }));
}

/**
 * The entries of a model select: the models by display name, in the catalog's order, after "None"
 * when `none` is its label. A `current` that is no row (a name the catalog holds and no row has)
 * is listed as it is, so the select never shows a model that is not what is set.
 */
export function modelEntries(rows: readonly Row[], current: string | null, none?: string): readonly SelectEntry[] {
  const entries: SelectEntry[] = [];
  if (none !== undefined) entries.push({ value: NONE, label: none }, { separator: true });
  for (const row of rows) entries.push({ value: row.key, label: row.display_name === '' ? row.key : row.display_name });
  if (current !== null && keyOfName(current, namedModels(rows)) === null) entries.push({ value: current, label: current });
  return entries;
}

/** `save_settings` for one key; a `null` takes the key out of the catalog (`catalog::save_settings`). */
export function saveSetting(key: string, value: string | null): ProductAction {
  return { action: 'save_settings', settings: { [key]: value } };
}

/** What the fallback select sends: "None" takes `fallback_model` out, so the default model stands in again. */
export function fallbackValue(choice: string): string | null {
  return choice === NONE ? null : choice;
}

/** A path that names a place of this PC from its root: `/…`, `C:\…`, `\\server\share`. A `~` is not one. */
export function isAbsolutePath(path: string): boolean {
  return path.startsWith('/') || path.startsWith('\\\\') || /^[a-zA-Z]:[\\/]/.test(path);
}

/**
 * The models folder as the product resolves it — the same rule the shell's own open of the folder
 * uses (`models_dir_of` of the library, behind `DesktopCore::open_models_folder`): the catalog's
 * `model_dir` when it names an absolute place, and else the product's `models` folder below its
 * data root, which is the folder the starter catalog writes, the folder a download places its file
 * in, and the folder a portable catalog's bare `models` stands for. `null` for a snapshot that has
 * said nothing yet.
 */
export function modelsFolderOf(product: ProductSnapshot | null): string | null {
  if (product === null) return null;
  const dir = text(product.catalog.settings, KEYS.modelDir);
  return dir !== null && isAbsolutePath(dir) ? dir : product.paths.models;
}
