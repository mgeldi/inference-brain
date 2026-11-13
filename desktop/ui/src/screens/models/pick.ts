// What a model picker knows about a catalog row: whether the model can start on this PC and, when it
// cannot, the one reason in a word; the glyph, the mark and the facts the row shows; the words of the
// picker. Nothing is judged here. The facts are the ones the Models screen already draws: the verdict
// the daemon served for the row (`fit`), whether the weights are on this PC, whether the engine the
// row names is installed (both are in `availability`) and whether a download of the weights runs.
//
// What the picker is for decides two things. `start` (the start page) is for a model that will be
// loaded now: a row that runs on another machine is not startable, and a row whose files, engine or
// download are not there cannot be chosen. `assign` (a role, the approval sidecar) names a model for
// later: a row that runs elsewhere is a model like any other, and no row is locked. In both, a model
// the daemon says does not fit stays behind the toggle with its reason and can still be chosen: the
// verdict is an estimate, and a start of such a row goes through the memory check (the modal), as the
// Load of the Models screen does. Pure, so that a test can run it over every scenario file.
import { shownQuant } from '../../lib/quant';
import type { ModelPickerWords } from '../../components/domain/ModelPicker';
import { searchTextOf, type PickerMark, type PickerOption } from '../../components/domain/pickerList';
import type { GlyphName } from '../../components/state/glyphs';
import type { I18n, MessageKey } from '../../i18n';
import type { ModelItem } from './items';
import { contextText, engineOf } from './words';

/** What a picker is for: loading the model now (`start`), or naming it for later (`assign`). */
export type Purpose = 'start' | 'assign';

/** Why a model cannot start on this PC: its weights are not here, its engine is not installed, it is too big, its weights are on the way, it runs on another machine, or its card is archived (its data was deleted). */
export type NotReadyWhy = 'file' | 'engine' | 'fit' | 'download' | 'remote' | 'archived';

export type Readiness = { readonly ready: true } | { readonly ready: false; readonly why: NotReadyWhy };

const READY: Readiness = { ready: true };

/**
 * Whether the model of `item` can start on this PC. A model that is loaded, loading or asleep, or that
 * the approval sidecar runs, has started already. Otherwise the daemon's verdict decides, through the
 * same reading of it the Models screen draws (`fitOf`): weights not here, engine not installed, too
 * big. A verdict the daemon did not give (`unknown`) is not a reason to hide a row. A model that runs
 * on another machine is ready to be assigned, and not to be started from here.
 */
export function readinessOf(item: ModelItem, purpose: Purpose): Readiness {
  // An archived card is not a model this PC can start: its data was deleted on purpose, and every
  // door that starts a model refuses it (`model_archived`).
  if (item.archived) return { ready: false, why: 'archived' };
  if (item.live !== null && item.live.kind !== 'failed') return READY;
  if (item.approval) return READY;
  if (item.download !== null) return { ready: false, why: 'download' };
  switch (item.fit.kind) {
    case 'not-here':
    case 'damaged':
      return { ready: false, why: 'file' };
    case 'engine-missing':
      return { ready: false, why: 'engine' };
    case 'too-big':
      return { ready: false, why: 'fit' };
    case 'remote':
      return purpose === 'start' ? { ready: false, why: 'remote' } : READY;
    case 'gpu':
    case 'system':
    case 'unknown':
      return READY;
  }
}

/**
 * Whether the row is shown but cannot be chosen: only for a start, and only where the host would
 * only refuse it (no weights, no engine, a download that is not done, a model that runs elsewhere).
 * A row that does not fit is chosen: the memory check decides.
 */
export function lockedOf(readiness: Readiness, purpose: Purpose): boolean {
  return purpose === 'start' && !readiness.ready && readiness.why !== 'fit';
}

const WHY_WORD = {
  file: 'modelPicker.why.file',
  engine: 'modelPicker.why.engine',
  fit: 'modelPicker.why.fit',
  download: 'modelPicker.why.download',
  remote: 'modelPicker.why.remote',
  archived: 'modelPicker.why.archived',
} as const satisfies Record<NotReadyWhy, MessageKey>;

/** The word at the right edge of the row of `item`, or `null` for a row that is ready and idle. */
function markOf(item: ModelItem, readiness: Readiness, i18n: I18n): PickerMark | null {
  const { live } = item;
  // A model that failed to start and cannot start now says why, not only that it failed.
  if (live !== null && !(live.kind === 'failed' && !readiness.ready)) {
    return { text: live.kind === 'ready' ? i18n.t('modelPicker.loaded') : i18n.dynamic(live.label), tone: live.kind === 'ready' ? 'good' : 'quiet' };
  }
  if (item.approval) return { text: i18n.dynamic('models.approval'), tone: 'good' };
  if (!readiness.ready) return { text: i18n.t(WHY_WORD[readiness.why]), tone: 'quiet' };
  return null;
}

/** The glyph of the row: the state of a model that has started, a dashed ring for one that cannot, a ring for one that can. */
function glyphOf(item: ModelItem, readiness: Readiness): GlyphName {
  if (item.live !== null && !(item.live.kind === 'failed' && !readiness.ready)) return item.live.glyph;
  if (item.approval) return 'ready';
  if (!readiness.ready) return readiness.why === 'download' ? 'dl' : 'none';
  return 'stopped';
}

/** Quant, context and engine, in the order a row shows them; the ones the row does not have are left out. */
function factsOf(item: ModelItem, i18n: I18n): readonly string[] {
  return [shownQuant(item.row), contextText(item.row.context, i18n), engineOf(item, i18n)].filter((fact) => fact !== '');
}

/** The picker's row for `item`. */
export function optionOf(item: ModelItem, i18n: I18n, purpose: Purpose): PickerOption {
  const readiness = readinessOf(item, purpose);
  const facts = factsOf(item, i18n);
  const { row } = item;
  return {
    key: item.key,
    name: item.name,
    facts,
    glyph: glyphOf(item, readiness),
    mark: markOf(item, readiness, i18n),
    ready: readiness.ready,
    locked: lockedOf(readiness, purpose),
    running: (item.live !== null && item.live.kind !== 'failed') || item.approval,
    // The name, the key and the alias, the repository and the file (`item.haystack`), then what a row shows: quant, context (as shown and in tokens) and engine.
    search: searchTextOf([item.haystack, ...facts, row.context > 0 ? String(row.context) : '']),
  };
}

/**
 * One row per item, in the catalog's order. A start lists an archived card, locked with its reason; a
 * role picker leaves it out, since a role that names it would start nothing.
 */
export function optionsOf(items: readonly ModelItem[], i18n: I18n, purpose: Purpose): readonly PickerOption[] {
  return items.filter((item) => purpose === 'start' || !item.archived).map((item) => optionOf(item, i18n, purpose));
}

/** The words of the picker in the language of `i18n`. */
export function pickerWords(i18n: I18n): ModelPickerWords {
  const { t, tn } = i18n;
  return {
    placeholder: t('modelPicker.placeholder'),
    list: t('modelPicker.list'),
    readyToStart: t('modelPicker.readyToStart'),
    notReadyHeading: t('modelPicker.notReadyHeading'),
    readyHeading: t('modelPicker.readyHeading'),
    showNotReady: (count) => t('modelPicker.showNotReady', { count: i18n.format.number(count) }),
    noMatch: (query) => t('modelPicker.noMatch', { query }),
    noMatchReady: (query) => t('modelPicker.noMatchReady', { query }),
    noneReady: t('modelPicker.noneReady'),
    results: (count) => tn('modelPicker.results', count),
    clear: t('modelPicker.clear'),
  };
}
