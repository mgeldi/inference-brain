// "Set as default" on a row: the action it sends and when the menu offers it. Pure: the row says
// whether it already is the default model, this says what the menu does about it.
import type { ProductAction } from '../../api';
import type { ModelItem } from './items';

/** `ProductAction::SetDefaultModel`: the catalog's `default_model` becomes the row's key (never its alias). */
export function setDefaultAction(item: ModelItem): ProductAction {
  return { action: 'set_default_model', key: item.key };
}

/** The menu offers it for every row but the one that already is the default. */
export function canSetDefault(item: ModelItem): boolean {
  return !item.isDefault;
}
