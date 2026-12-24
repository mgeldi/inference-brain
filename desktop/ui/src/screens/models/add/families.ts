// The models "Add a model" lists by itself, as data: every engine's catalog entries put together into
// one row for a model, with its editions (Original, Uncensored, ...), the engines that run it here and
// the versions of each. This file decides what a row shows first and in which order the rows stand:
// what can be used at once, then what needs an engine update, then what needs an engine. An engine
// that cannot run on this PC takes no part in any of it; its entries are kept only so that the
// model's page can name it with the reason. Pure and without words.
import type { ProductSnapshot } from '../../../api';
import type { Pair } from '../../../api/pairs';
import { matches, searchTextOf, searchWords } from '../../../components/domain/pickerList';
import { BYTES_PER_GIB } from '../../../lib/size';
import { backendCatalog, preferredQuant, type BackendCatalogEntry } from '../../engines/backendCatalog';
import { engineOptions, enginePlaces, type EngineAccess } from '../../engines/engineAccess';
import { registeredFile, type RegisteredEngineModel } from '../../engines/registeredEngineModels';
import catalogSizes from '../../huggingface/catalogSizes.json';
import { releaseRuntimes } from '../../huggingface/releaseModels';

/** What stands between the person and the model: nothing, an engine update, an engine, or the PC. */
export type ChoiceState = 'ready' | 'update' | 'install' | 'blocked';
/** Where the file goes by its size: the card, card and system memory, or nowhere; `null` when no size is known. */
export type ChoiceFit = 'card' | 'memory' | 'none' | null;

const EDITIONS = ['Original', 'Abliterated', 'Uncensored', 'Uncensored Heretic'] as const;
export type Edition = (typeof EDITIONS)[number];

/** One file of one repository on one engine. */
export interface Choice {
  readonly id: string;
  readonly backend: string;
  readonly entry: BackendCatalogEntry;
  readonly edition: Edition;
  readonly access: EngineAccess;
  readonly state: ChoiceState;
  readonly bytes: number | null;
  readonly fit: ChoiceFit;
  /** The setup the library judged for this very file, when there is one. */
  readonly pair: Pair | null;
  /** The file is a model of the engine already. */
  readonly here: boolean;
  /** The registered file of another engine that this choice can use as it is. */
  readonly existing: string | null;
}

export interface Family {
  readonly key: string;
  readonly name: string;
  readonly choices: readonly Choice[];
}

/** A family as the list draws it: the choice it stands for, and those the search and filters left. */
export interface FamilyRow {
  readonly family: Family;
  readonly shown: Choice;
  readonly choices: readonly Choice[];
  readonly recommended: boolean;
}

/** The memory of this PC, in bytes; `null` where the inventory states none. */
export interface Memory {
  readonly card: number | null;
  readonly system: number | null;
}

const SIZES: Readonly<Record<string, number>> = catalogSizes;
const EDITION = / (Uncensored Heretic|Uncensored|Abliterated)$/;
/** What stays free on the card for the engine and its cache, as in the library's own check of a listing. */
const RESERVE = 2 * BYTES_PER_GIB;
/** Engines that keep the whole model on the card. */
const CARD_ONLY: ReadonlySet<string> = new Set(['vllm', 'ninfer']);

function editionOf(label: string): { readonly name: string; readonly edition: Edition } {
  const found = EDITIONS.find((edition) => edition === EDITION.exec(label)?.[1]);
  return { name: label.replace(EDITION, ''), edition: found ?? 'Original' };
}

function keyOfName(name: string): string {
  return name.toLowerCase().split(/[\s-]+/).filter((word) => word !== 'it').join('');
}

export function fitOf(bytes: number | null, memory: Memory, backend: string): ChoiceFit {
  if (bytes === null || memory.card === null) return null;
  if (bytes <= memory.card - RESERVE) return 'card';
  if (CARD_ONLY.has(backend)) return 'none';
  if (memory.system === null) return null;
  return bytes <= memory.card + memory.system - RESERVE ? 'memory' : 'none';
}

function pairOf(product: ProductSnapshot, entry: BackendCatalogEntry, backend: string): Pair | null {
  for (const list of product.pairs.lists) {
    const all = [...(list.top === null ? [] : [list.top]), ...list.alternatives, ...(list.by_engine ?? []).flatMap((engine) => [engine.top, ...engine.alternatives])];
    const found = all.find((pair) => pair.backend === backend && pair.repo === entry.target.repo && (entry.pairId === undefined ? pair.file === entry.target.file : pair.id === entry.pairId));
    if (found?.setup.kind === 'one_button' && found.placement !== null && found.placement.kind !== 'unknown') return found;
  }
  return null;
}

/** Every listed model as a family. `engine` keeps one engine's entries (the setup's chosen engine). */
export function familiesOf(product: ProductSnapshot, registered: readonly RegisteredEngineModel[], memory: Memory, engine: string | null = null): readonly Family[] {
  const families = new Map<string, { name: string; choices: Choice[] }>();
  for (const { backend, access } of engineOptions(product)) {
    if (engine !== null && backend !== engine) continue;
    for (const entry of backendCatalog(backend, product.hardware.os)) {
      const { name, edition } = editionOf(entry.label);
      const key = keyOfName(name);
      const pair = pairOf(product, entry, backend);
      const bytes = SIZES[`${entry.target.repo}/${entry.target.file}`] ?? pair?.size_bytes ?? null;
      const files = registered.filter((row) => registeredFile(row, entry));
      const placed = pair?.placement?.kind === 'card' ? 'card' : pair === null ? null : 'memory';
      const choice: Choice = {
        id: `${backend}/${entry.target.repo}/${entry.target.file}`, backend, entry, edition, access, bytes, pair,
        state: access.state === 'blocked' ? 'blocked' : access.state === 'installable' ? 'install'
          : releaseRuntimes(product.runtimes, entry.target.release).length > 0 ? 'ready' : 'update',
        fit: placed ?? fitOf(bytes, memory, backend),
        here: files.some((row) => row.backend === backend),
        existing: entry.route === undefined ? files.find((row) => row.backend !== backend && row.local)?.artifact ?? null : null,
      };
      const family = families.get(key);
      if (family === undefined) families.set(key, { name, choices: [choice] });
      else {
        family.choices.push(choice);
        if (name.length < family.name.length || (name.length === family.name.length && name < family.name)) family.name = name;
      }
    }
  }
  return [...families].map(([key, family]) => ({ key, ...family }));
}

const STATES: readonly ChoiceState[] = ['ready', 'update', 'install', 'blocked'];
const FITS: readonly ChoiceFit[] = ['card', 'memory', null, 'none'];

/** The version to start on among those of one engine and edition. */
function versionOf(choices: readonly Choice[], ram: number | null): Choice | undefined {
  const pair = choices.filter((choice) => choice.pair !== null).at(-1);
  if (pair !== undefined) return pair;
  const wanted = preferredQuant(choices.map((choice) => choice.entry), ram);
  const preferred = choices.find((choice) => choice.entry === wanted);
  if (preferred === undefined || preferred.fit === 'card' || preferred.fit === null) return preferred;
  const largest = (fit: ChoiceFit): Choice | undefined =>
    choices.filter((choice) => choice.fit === fit).reduce<Choice | undefined>((best, choice) => ((choice.bytes ?? 0) > (best?.bytes ?? 0) ? choice : best), undefined);
  const onCard = largest('card');
  if (preferred.fit === 'none') return onCard ?? largest('memory') ?? preferred;
  // A version nearly as large that fits the card is the better start; a much smaller one is not.
  return onCard !== undefined && (onCard.bytes ?? 0) >= 0.6 * (preferred.bytes ?? 0) ? onCard : preferred;
}

/** The choice a family stands for among `choices`: the edition first, then the least work, then the engine's place. */
export function bestChoice(choices: readonly Choice[], product: ProductSnapshot): Choice | undefined {
  const place = enginePlaces(product);
  const [first] = [...choices].sort((left, right) =>
    EDITIONS.indexOf(left.edition) - EDITIONS.indexOf(right.edition)
    || STATES.indexOf(left.state) - STATES.indexOf(right.state)
    || place(left.backend) - place(right.backend));
  if (first === undefined) return undefined;
  return versionOf(choices.filter((choice) => choice.edition === first.edition && choice.backend === first.backend && choice.state === first.state), product.hardware.memory_bytes);
}

export function editionsOf(choices: readonly Choice[]): readonly Edition[] {
  return EDITIONS.filter((edition) => choices.some((choice) => choice.edition === edition));
}

/** The engines of `choices`, in the order the choices stand. */
export function backendsOf(choices: readonly Choice[]): readonly string[] {
  return [...new Set(choices.map((choice) => choice.backend))];
}

export interface Narrowing {
  readonly query: string;
  readonly engine: string | null;
  readonly fitsOnly: boolean;
  /** The engine as a person writes it, which a search reads too. */
  readonly engineName: (backend: string) => string;
  readonly locale: string;
}

export interface Listing {
  readonly rows: readonly FamilyRow[];
  /** Models left out because no engine that runs them works on this PC. */
  readonly hidden: readonly Family[];
}

function searched(family: Family, choice: Choice, words: readonly string[], engineName: Narrowing['engineName']): boolean {
  const { entry } = choice;
  return matches({ search: searchTextOf([family.name, entry.label, choice.edition, entry.quant, entry.target.repo, entry.target.file, engineName(choice.backend)]) }, words);
}

/** Sizes that fit the card run from the largest down (the better model first), the others from the smallest up. */
function bySize(left: Choice, right: Choice): number {
  const [a, b] = [left.bytes, right.bytes];
  if (a === null || b === null) return Number(a === null) - Number(b === null);
  return left.fit === 'card' ? b - a : a - b;
}

/**
 * The rows of the list, in order: what works now, the library's recommendations for this PC, what fits,
 * the models most engines run here, then the size and the name, for what the person typed and filtered.
 */
export function listingOf(families: readonly Family[], product: ProductSnapshot, narrowing: Narrowing): Listing {
  const words = searchWords(narrowing.query);
  const hidden: Family[] = [];
  const rows: (FamilyRow & { readonly rank: number })[] = [];
  const general = product.pairs.lists.find((list) => list.purpose === 'general');
  const recommended = [...(general?.top == null ? [] : [general.top]), ...(general?.alternatives ?? [])].map((pair) => pair.id);
  for (const family of families) {
    const found = family.choices.filter((choice) => (narrowing.engine === null || choice.backend === narrowing.engine) && searched(family, choice, words, narrowing.engineName));
    if (found.length === 0) continue;
    const usable = found.filter((choice) => choice.state !== 'blocked');
    if (usable.length === 0) {
      if (family.choices.every((choice) => choice.state === 'blocked')) hidden.push(family);
      continue;
    }
    const choices = narrowing.fitsOnly ? usable.filter((choice) => choice.fit === 'card' || choice.fit === 'memory') : usable;
    const shown = bestChoice(choices, product);
    if (shown === undefined) continue;
    const places = choices.flatMap((choice) => (choice.pair === null ? [] : [recommended.indexOf(choice.pair.id)])).filter((place) => place >= 0);
    const rank = places.length === 0 ? Number.MAX_SAFE_INTEGER : Math.min(...places);
    rows.push({ family, shown, choices, rank, recommended: rank === 0 });
  }
  rows.sort((left, right) =>
    STATES.indexOf(left.shown.state) - STATES.indexOf(right.shown.state)
    || left.rank - right.rank
    || FITS.indexOf(left.shown.fit) - FITS.indexOf(right.shown.fit)
    || backendsOf(right.choices).length - backendsOf(left.choices).length
    || bySize(left.shown, right.shown)
    || left.family.name.localeCompare(right.family.name, narrowing.locale));
  return { rows, hidden };
}
