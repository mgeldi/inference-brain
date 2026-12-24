// The state of "Add a model": the text of its one search field, the filters, and the listed model
// that is open. The window and the setup's model step each hold one; what Hugging Face is asked for
// and every download belong to `useHuggingFace`, which this feeds. Opening a listed model looks up
// its one repository (licence, exact size, checksum); typing asks nobody anything.
import { useCallback, useDeferredValue, useEffect, useMemo, useRef, useState } from 'react';

import { useAppState } from '../../../app/AppContext';
import { useI18n } from '../../../i18n/react';
import { registeredModels } from '../../engines/registeredEngineModels';
import { engineLabel } from '../../engines/words';
import { useHuggingFace, type HuggingFace, type Target } from '../../huggingface/useHuggingFace';
import { supportsVllmReleases } from '../vllmReleases';
import { addressOf } from './address';
import { bestChoice, familiesOf, listingOf, type Choice, type Family, type Listing, type Memory } from './families';

/** What the page of a listed model leads to. */
export type Way =
  /** The file is downloaded here. */
  | 'download'
  /** The library's own setup of the pair. */
  | 'setup'
  /** The setup exists, and the library has not placed it on this PC. */
  | 'unplaced'
  /** vLLM takes the model by its ID. */
  | 'reference'
  /** The file is here for another engine. */
  | 'existing';

export function wayOf(choice: Choice, local: boolean): Way {
  const { route } = choice.entry;
  if (route === 'vllm') return 'reference';
  if (route !== 'folder' && choice.pair !== null && choice.entry.pairId !== undefined) return 'setup';
  if (route === 'pair') return 'unplaced';
  return local && choice.existing !== null ? 'existing' : 'download';
}

/** Arrow keys choose as they move: a lookup of another repository waits until they rest. */
const REST_MS = 300;
const BYTES_PER_MIB = 1024 ** 2;

export interface ModelBrowser {
  readonly hf: HuggingFace;
  readonly listing: Listing | null;
  readonly engineFilter: string | null;
  readonly setEngineFilter: (backend: string | null) => void;
  /** The engine is given (the setup's step before) and not a filter. */
  readonly fixedEngine: string | null;
  readonly fitsOnly: boolean;
  readonly setFitsOnly: (only: boolean) => void;
  /** Enter or the button: asks Hugging Face, opens what a link names, or takes a path to the form. */
  readonly submit: () => void;
  /** What was typed and cannot be used. */
  readonly refused: 'badLink' | 'path' | null;
  readonly family: Family | null;
  readonly choice: Choice | null;
  readonly openFamily: (family: Family, shown: Choice) => void;
  readonly choose: (choice: Choice) => void;
  /** Leaves the listed model for its repository with every file. */
  readonly openRepository: () => void;
  readonly closeFamily: () => void;
  /** The family whose row takes the focus when the list is drawn again. */
  readonly returnTo: string | null;
  /** Whether the holder can add a file or an ID through the form. */
  readonly local: boolean;
  /** An installed vLLM takes models by ID. */
  readonly references: boolean;
  readonly memory: Memory;
  readonly reset: () => void;
}

interface Options {
  readonly engine?: string | null;
  readonly visible?: boolean;
  readonly catalogTarget?: Target | null;
  readonly followExisting?: boolean;
  readonly onAdded: (added: { readonly key: string; readonly name: string }) => void;
  /** Opens the form with a path the person typed; absent where the holder has no form. */
  readonly onPath?: (path: string) => void;
}

function targetOf(choice: Choice, local: boolean): Target | null {
  return wayOf(choice, local) === 'download' ? choice.entry.target : null;
}

export function useModelBrowser({ engine = null, visible = true, catalogTarget = null, followExisting = true, onAdded, onPath }: Options): ModelBrowser {
  const i18n = useI18n();
  const product = useAppState((state) => state.product);
  const served = useAppState((state) => state.dashboard?.models.models);
  const cardMib = useAppState((state) => state.dashboard?.gpu?.memory_total_mib ?? state.product?.hardware.gpu[0]?.memory_mib ?? null);
  const system = useAppState((state) => state.product?.hardware.memory_bytes ?? null);
  const [engineFilter, setEngineFilter] = useState<string | null>(null);
  const [fitsOnly, setFitsOnly] = useState(false);
  const [openKey, setOpenKey] = useState<string | null>(null);
  const [chosenId, setChosenId] = useState<string | null>(null);
  const [returnTo, setReturnTo] = useState<string | null>(null);
  const [refused, setRefused] = useState<'badLink' | 'path' | null>(null);
  const local = onPath !== undefined;
  const memory = useMemo<Memory>(() => ({ card: cardMib === null ? null : cardMib * BYTES_PER_MIB, system }), [cardMib, system]);
  const families = useMemo(() => {
    if (product === null) return [];
    const all = familiesOf(product, registeredModels(product, served ?? []), memory, engine);
    // Without the form there is no place for a model by ID, and the setup lists its own pairs above.
    return local ? all : all.map((family) => ({ ...family, choices: family.choices.filter((choice) => wayOf(choice, false) === 'download') })).filter((family) => family.choices.length > 0);
  }, [product, served, memory, engine, local]);
  const family = families.find((candidate) => candidate.key === openKey) ?? null;
  const choice = family?.choices.find((candidate) => candidate.id === chosenId) ?? null;
  const hf = useHuggingFace({
    visible, followExisting, onAdded,
    engine: engine ?? choice?.backend ?? engineFilter,
    catalogTarget: catalogTarget ?? (choice === null ? null : targetOf(choice, local)),
  });
  const { seek, reset: resetHub, closeRepo, query } = hf;
  const typed = useDeferredValue(query);
  const listing = useMemo(() => product === null ? null : listingOf(families, product, {
    query: typed, engine: engineFilter, fitsOnly, engineName: (backend) => engineLabel(i18n, backend), locale: i18n.locale,
  }), [families, product, typed, engineFilter, fitsOnly, i18n]);

  const rest = useRef<number | undefined>(undefined);
  const settle = useCallback((): void => {
    window.clearTimeout(rest.current);
  }, []);
  useEffect(() => settle, [settle]);
  const look = (next: Choice, wait: number): void => {
    settle();
    const target = targetOf(next, local);
    if (target === null) closeRepo();
    else if (wait === 0) seek(target);
    else rest.current = window.setTimeout(() => { latest.current(target); }, wait);
  };
  // The timer runs after a later render: it must ask with that render's state.
  const latest = useRef(seek);
  useEffect(() => {
    latest.current = seek;
  }, [seek]);

  const reset = useCallback((): void => {
    settle();
    resetHub();
    setEngineFilter(null);
    setFitsOnly(false);
    setOpenKey(null);
    setReturnTo(null);
    setRefused(null);
  }, [settle, resetHub]);

  return {
    hf: { ...hf, setQuery: (next) => {
      setRefused(null);
      hf.setQuery(next);
    } },
    listing, engineFilter, setEngineFilter, fixedEngine: engine, fitsOnly, setFitsOnly, refused, family, choice, returnTo, local, memory, reset,
    references: local && (product?.runtimes ?? []).some((runtime) => runtime.backend === 'vllm' && supportsVllmReleases(runtime.version)),
    submit: () => {
      const address = addressOf(query);
      setRefused(address.kind === 'badLink' ? 'badLink' : address.kind === 'path' && !local ? 'path' : null);
      if (address.kind === 'words') hf.runSearch();
      else if (address.kind === 'repo') seek({ repo: address.repo, file: address.file });
      else if (address.kind === 'path') onPath?.(address.path);
    },
    openFamily: (next, shown) => {
      setOpenKey(next.key);
      setChosenId(shown.id);
      setReturnTo(null);
      look(shown, 0);
    },
    choose: (next) => {
      setChosenId(next.id);
      look(next, next.entry.target.repo === choice?.entry.target.repo ? 0 : REST_MS);
    },
    openRepository: () => {
      settle();
      setOpenKey(null);
      if (hf.open !== null) hf.openRepo(hf.open);
    },
    closeFamily: () => {
      settle();
      setReturnTo(openKey);
      setOpenKey(null);
      closeRepo();
    },
  };
}

/** The choice to move to when the person picks another edition or engine of the open model. */
export function moveTo(family: Family, product: Parameters<typeof bestChoice>[1], keep: (choice: Choice) => boolean): Choice | null {
  const choices = family.choices.filter(keep);
  const usable = choices.filter((choice) => choice.state !== 'blocked');
  return bestChoice(usable.length === 0 ? choices : usable, product) ?? null;
}

/** One repository or a download has the whole view. A lookup that found nothing goes back to the list, which says so. */
export function onHubPage(hf: HuggingFace): boolean {
  return hf.run !== null || hf.open !== null || (hf.lookup !== null && hf.search.phase !== 'done');
}
