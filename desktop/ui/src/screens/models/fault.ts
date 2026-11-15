// What keeps a card from starting as it is set up, read once from the catalog summary
// (`file_fault` and `fault_detail`, the product service's `setup_fault`), with its sentence and its
// ways out. One reading for every place that shows such a row: the card and the list, the model
// page, Home's head and the setup's memory step, so none of them offers a start that fails and
// each says the same reason. Pure, no state.
import type { Pair, ProductSnapshot, PurposeList } from '../../api';
import type { I18n } from '../../i18n';
import { strataRefusalOf, type StrataRefusal } from './finishSetup';

/** The fault of a card, by what the person can do about it. */
export type CardFault =
  /** Strata's row without its pack: "Finish setup" prepares it. */
  | { readonly kind: 'prepare' }
  /** A file Strata does not run: added again under llama.cpp, or removed. */
  | { readonly kind: 'strata'; readonly reason: StrataRefusal; readonly architecture: string }
  /** A model folder that lacks a file its engine needs, named when the check found it. */
  | { readonly kind: 'member'; readonly member: string | null }
  /** A file that is no whole model (`model_file::soundness`). */
  | { readonly kind: 'file' };

/** The card fault of a code and its detail; `null` for no fault. */
export function cardFaultOf(code: string | null, detail: unknown): CardFault | null {
  if (code === null) return null;
  const body = typeof detail === 'object' && detail !== null ? detail : {};
  switch (code) {
    case 'model_needs_preparing':
      return { kind: 'prepare' };
    case 'strata_cannot_run': {
      const refusal = strataRefusalOf({ ...body, error_code: code });
      return refusal === null ? { kind: 'strata', reason: 'architecture', architecture: '?' } : { kind: 'strata', ...refusal };
    }
    case 'member_missing': {
      const member: unknown = Reflect.get(body, 'member');
      return { kind: 'member', member: typeof member === 'string' && member !== '' ? member : null };
    }
    default:
      return { kind: 'file' };
  }
}

/** The fault of the catalog row `key`, as the product service judged it; `null` when it can start. */
export function faultOfKey(product: ProductSnapshot | null, key: string): CardFault | null {
  const row = product?.catalog.models.find((model) => model.key === key);
  return row === undefined ? null : cardFaultOf(row.file_fault, row.fault_detail);
}

/** The keys of the catalog rows that cannot start as they are set up: never offered as a pick. */
export function faultedKeys(product: ProductSnapshot | null): ReadonlySet<string> {
  return new Set((product?.catalog.models ?? []).filter((model) => model.file_fault !== null).map((model) => model.key));
}

/** The served rows a pick may offer (the setup's model step): every one but those that cannot start as they are set up. */
export function startableRows<Row extends { readonly key: string }>(rows: readonly Row[], product: ProductSnapshot | null): readonly Row[] {
  const faulted = faultedKeys(product);
  return faulted.size === 0 ? rows : rows.filter((row) => !faulted.has(row.key));
}

/** Why the card does not start, with the way out, in the window's words; `engine` is the row's engine by name. */
export function faultSentence(fault: CardFault, engine: string, i18n: I18n): string {
  switch (fault.kind) {
    case 'prepare':
      return i18n.t('models.fit.needsPreparing', { engine });
    case 'strata':
      return fault.reason === 'own_path'
        ? i18n.t('models.fit.strataOwnPath')
        : i18n.t('models.fit.strataCannotRun', { architecture: fault.architecture });
    case 'member':
      return fault.member === null
        ? i18n.t('models.fit.folderIncomplete', { engine })
        : i18n.t('models.fit.folderMissing', { engine, member: fault.member });
    case 'file':
      return i18n.t('models.fit.damaged');
  }
}

/** A way out of a fault: add the file to llama.cpp, set up the released model, choose another folder, remove the card. */
export type FaultWay = 'llama' | 'pair' | 'folder' | 'remove';

/** What the fault offers, in the order the buttons stand; `remove` only where the place can remove a card. */
export function faultWaysOf(fault: CardFault, options: { readonly llama: boolean; readonly pair: boolean; readonly remove: boolean }): readonly FaultWay[] {
  const ways: FaultWay[] = [];
  if (fault.kind === 'strata' && options.llama) ways.push('llama');
  if (fault.kind === 'member') {
    if (options.pair) ways.push('pair');
    ways.push('folder');
  }
  if ((fault.kind === 'strata' || fault.kind === 'member') && options.remove) ways.push('remove');
  return ways;
}

/** The released model of `backend` the recommendation offers on this PC and that is not here yet: the pair set up by button. */
export function pairForEngine(lists: readonly PurposeList[], backend: string): Pair | null {
  const all = lists.flatMap((list) => [
    ...(list.top === null ? [] : [list.top]),
    ...list.alternatives,
    ...(list.by_engine ?? []).flatMap((group) => [group.top, ...group.alternatives]),
  ]);
  return all.find((pair) => pair.backend === backend && pair.already_here === null) ?? null;
}
