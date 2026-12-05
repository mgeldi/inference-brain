// What keeps a card from starting as it is set up, read once from the catalog summary
// (`file_fault` and `fault_detail`, the product service's `setup_fault`), with its sentence and its
// ways out. One reading for every place that shows such a row: the card and the list, the model
// page, Home's head and the setup's memory step, so none of them offers a start that fails and
// each says the same reason. Pure, no state.
import type { Pair, ProductSnapshot, PurposeList } from '../../api';
import type { I18n, MessageKey } from '../../i18n';
import { freeTokenRefusalOf } from './addModel';
import { strataRefusalOf, type StrataRefusal } from './finishSetup';

/** The fault of a card, by what the person can do about it. */
export type CardFault =
  /** Strata's row without its pack: "Finish setup" prepares it. */
  | { readonly kind: 'prepare' }
  | { readonly kind: 'freetoken'; readonly architecture: string }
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
    case 'freetoken_gguf_architecture': {
      return { kind: 'freetoken', architecture: freeTokenRefusalOf({ ...body, error_code: code }) ?? '?' };
    }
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

/** Why the card does not start, without the ways out, in the window's words. */
function reasonOf(fault: CardFault, engine: string, i18n: I18n): string {
  switch (fault.kind) {
    case 'prepare':
      return i18n.t('models.fit.needsPreparing', { engine });
    case 'freetoken':
      return i18n.t('models.fit.freetokenArchitecture', { architecture: fault.architecture });
    case 'strata':
      if (fault.reason === 'qwen4_gguf') return i18n.t('models.addSheet.strata.qwen4_gguf');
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

/**
 * A way out of a fault: finish the setup (Strata's pack), add the file to llama.cpp, set up
 * llama.cpp first where it is not installed (on the Engines page), set up the released model,
 * choose another folder, remove the card.
 */
export type FaultWay = 'finish' | 'llama' | 'engine' | 'pair' | 'folder' | 'remove';

/** The words of each way inside the fault's sentence, joined as a list ("A, B or C"). */
const WAY_WORDS = {
  finish: 'models.fault.way.finish',
  llama: 'models.fault.way.llama',
  engine: 'models.fault.way.engine',
  pair: 'models.fault.way.pair',
  folder: 'models.fault.way.folder',
  remove: 'models.fault.way.remove',
} as const satisfies Record<FaultWay, MessageKey>;

/**
 * Why the card does not start, with the ways out that the place shows as buttons (`ways`, from
 * [`faultWaysOf`]) and none other: a sentence never names a button the place withholds. Without
 * ways (the setup's memory step) it is the reason alone. `engine` is the row's engine by name.
 */
export function faultSentence(fault: CardFault, engine: string, i18n: I18n, ways: readonly FaultWay[] = []): string {
  const reason = reasonOf(fault, engine, i18n);
  const phrases = ways.map((way) => i18n.t(WAY_WORDS[way]));
  const last = phrases.pop();
  if (last === undefined) return reason;
  const list = phrases.length === 0 ? last : `${phrases.join(', ')} ${i18n.t('models.fault.way.or')} ${last}`;
  const clause = list.charAt(0).toLocaleUpperCase(i18n.locale) + list.slice(1);
  return i18n.t('models.fit.withWays', { reason, ways: clause });
}

/** What a place can offer: llama.cpp installed, the released model on offer, a removal of the card. */
export interface FaultOptions {
  readonly llama: boolean;
  readonly pair: boolean;
  readonly remove: boolean;
}

/**
 * What the fault offers, in the order the buttons stand: the pack's finish; for a file Strata does
 * not run, the add to llama.cpp, or llama.cpp's own setup first where it is not installed; for a
 * folder that lacks a file, the released model where it is on offer and another folder; `remove`
 * only where the place can remove a card. A damaged file offers none.
 */
export function faultWaysOf(fault: CardFault, options: FaultOptions): readonly FaultWay[] {
  const remove: readonly FaultWay[] = options.remove ? ['remove'] : [];
  switch (fault.kind) {
    case 'prepare':
      return ['finish'];
    case 'freetoken':
    case 'strata':
      return [options.llama ? 'llama' : 'engine', ...remove];
    case 'member':
      return [...(options.pair ? (['pair'] as const) : []), 'folder', ...remove];
    case 'file':
      return [];
  }
}

/** The llama.cpp runtime a file Strata does not run is added to, when one is installed. */
export function llamaRuntimeOf(product: ProductSnapshot | null): ProductSnapshot['runtimes'][number] | null {
  return (product?.runtimes ?? []).find((runtime) => runtime.backend === 'llama-cpp') ?? null;
}

/** The ways out of `fault` for a row of `backend` as `product` stands: one reading for the sentence and the buttons. */
export function faultWaysIn(fault: CardFault, product: ProductSnapshot | null, backend: string, remove: boolean): readonly FaultWay[] {
  return faultWaysOf(fault, {
    llama: llamaRuntimeOf(product) !== null,
    pair: pairForEngine(product?.pairs.lists ?? [], backend) !== null,
    remove,
  });
}

/** [`faultWaysIn`] for the catalog row `key`, by the engine the catalog names for it: Home's head and the model page. */
export function faultWaysForKey(fault: CardFault, product: ProductSnapshot | null, key: string, remove: boolean): readonly FaultWay[] {
  const backend = product?.catalog.models.find((model) => model.key === key)?.backend ?? '';
  return faultWaysIn(fault, product, backend, remove);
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
