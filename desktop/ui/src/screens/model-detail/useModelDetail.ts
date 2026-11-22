// Everything the model page knows and does, in one place: the row and where it runs, the preview of
// what is saved and of what is staged, the slider and the choices, the way out of a memory that does
// not fit, and the apply. The components draw it and own nothing.
import { useCallback, useMemo, useState } from 'react';

import type { ModelRow } from '../../api';
import type { ProfileFacts } from '../../api/expert';
import type { ContextReach, KnobEdit, ProfilePreview } from '../../api/preview';
import type { StagedReader } from '../../api/vision';
import { useApi, useAppState, useDashboard, useSharedState } from '../../app/AppContext';
import { gpuMemoryOf } from '../home/homeData';
import { upgradeOf, type Upgrade } from '../recipes/UpgradeAction';
import { fieldsFor, catalogRowOf, slotFactor } from './apply';
import type { PresetId, ThinkingId } from './choices';
import { runningContext } from './context';
import { ceilingOf, exactEntryOf, type ExactEntry } from './exact';
import { bookOf, identityOf, savedIdentity, type IdentityState } from './identity';
import type { Availability } from './knobs';
import { cardRailOf, needOf, ramBaseOf, type CardRail, type RamBase } from './rail';
import type { Reading } from './reading';
import type { VisionState } from './vision';
import { answeringFor, followersOf, memoryNoteOf, shownOf, type Follower, type MemoryNote } from './shown';
import { isRunning, restartOf, savesConversation, type Restart } from './restart';
import { PRESET_FIELDS } from './expert/profile';
import { costCandidates } from './candidates';
import { useOptionCosts, type CostPrices } from './useCosts';
import { argsOfRow } from './expert/raw';
import { useProfileFacts } from './expert/useProfileFacts';
import { editsOf, NOTHING_STAGED, unsetOf, type Staged } from './staging';
import { ceilingWith, extensionOf, reachOf, withoutExtension, type Extension } from './reach';
import { useApply, type UseApply } from './useApply';
import { useMemoryFix } from './useMemoryFix';
import { useProfilePreview } from './usePreview';
import { useKept, useStable } from './stable';
import { useStagedSetters } from './useStagedSetters';

export interface ModelDetail {
  readonly row: ModelRow;
  readonly name: string;
  readonly running: boolean;
  /** The memory the running launch has, when this model runs. */
  readonly runningContext: number | null;
  readonly stops: readonly number[];
  /** The stop the slider is at: where the row's memory is, or where it was moved to. `null` for a row that states none, which the control says and does not draw as a stop. */
  readonly contextIndex: number | null;
  readonly contextAvailability: Availability;
  /** The figures the memory bounds that the row states above the bound, as the staged launch carries them. */
  readonly followers: readonly Follower[];
  /** What the memory and the rope scaling of the row say of each other, when something. */
  readonly memoryNote: MemoryNote | null;
  /** What is saved, as the preview reads the catalog. */
  readonly baseline: ProfilePreview | null;
  /** How far the model's memory is known to reach (`context_reach` of what is saved); `null` where the file states no length. The stops past `trained_tokens` are the extended zone. */
  readonly reach: ContextReach | null;
  /** What the slider may write past the trained length for this model on this engine, or `null`: nothing is offered, or the page is the setup wizard's. */
  readonly extension: Extension | null;
  /** The shown launch runs past the trained length with a rope scaling: the memory is extended. */
  readonly extended: boolean;
  /** The preview whose gates the controls follow: what is saved, or (while raw arguments are being typed) what they would make. */
  readonly gated: ProfilePreview | null;
  /** What the rail shows: the staged edits when there are any, else what is saved. */
  readonly shown: ProfilePreview | null;
  /** The card's figures of the estimate; the host's memory is `ramBase`, and the panel that draws it reads the host itself (`useRam`). */
  readonly rail: CardRail | null;
  /** What the rail's system memory rows are made of besides what the host uses now, which moves at every poll (`rail.ts`). */
  readonly ramBase: RamBase | null;
  readonly pending: boolean;
  readonly error: string | null;
  /** The saved row could not be read for its launch (the preview refused it) and nothing is staged: the start would be refused the same way. */
  readonly baselineFailed: boolean;
  readonly staged: Staged;
  /** "Move the rest to system memory" is staged: what `staged.placeRest` says, for the sections that are not drawn again for a step of the slider (`settled.ts`). */
  readonly placeRest: boolean;
  /** The raw arguments staged, while they differ from the saved ones (`staged.args`); `null` while they do not. */
  readonly stagedArgs: readonly string[] | null;
  readonly edits: readonly KnobEdit[];
  /** The profile fields that leave the row with the edits: the rope fields of an extension the memory went back from. */
  readonly unset: readonly string[];
  /** Something is staged that apply would save, or a typed entry is still open: typed edits, raw arguments that differ from the saved ones, a changed name. */
  readonly dirty: boolean;
  /** Something is staged for the launch (typed edits or raw arguments), as against only a name. */
  readonly launchDirty: boolean;
  /** An entry is typed that cannot be saved as it stands (a name for apps another row has, a memory size that is not a number), or has not been taken over yet. */
  readonly held: boolean;
  /** Whether applying restarts the model that runs: a new name alone does not need it. */
  readonly restarts: boolean;
  /** The exact memory size as the field shows it. */
  readonly exact: ExactEntry;
  /** The name and the names for apps, as drafted and as they would be written. */
  readonly identity: IdentityState;
  /** The raw arguments the catalog row has. */
  readonly savedArgs: readonly string[];
  /** Whether the daemon previews raw arguments that are not saved (else the preview shows what is saved). */
  readonly previewsArgs: boolean
  /** Whether the daemon can say what the model file and the engine build are (the read of the Expert view, taken once for the page). */
  readonly factsKnown: boolean;
  /** What the file and the build are: the layers, the MTP head, the cache types, the locks. `null` until the shell answers, or for a daemon that cannot say. */
  readonly facts: ProfileFacts | null;
  /** Whether the model file carries the MTP head; `null` when the library could not read it. The presets are built for it. */
  readonly mtpHead: boolean | null;
  /** Whether the start loads draft layers of their own (Strata's complete `--mtp` folder). */
  readonly draftLayers: boolean;
  /** What the row's setup would still add (the draft layers, MTP), `null` when nothing (`upgradeOf`) and for an archived card. */
  readonly upgrade: Upgrade | null;
  /** Whether the model file's chat template asks the model to think; `null` when it says nothing. */
  readonly thinks: boolean | null;
  readonly preset: PresetId | null;
  /** The images switch: what the row has or what is staged, whether there is a switch, and the words of the line under it (`vision.ts`). */
  readonly vision: VisionState;
  /** The thinking as the row has it, or as it is staged; `known(null)` is a row that sets none, `unknown` an engine with no thinking setting. */
  readonly thinking: Reading<ThinkingId | null>;
  /** The price of each option the page draws, by the page's own id, from one read of the row:
   * the preset cards, the placement and cache choices, the look-ahead (`useCosts.ts`). */
  readonly costs: CostPrices;
  readonly memoryFix: number | null;
  readonly restart: Restart;
  readonly savesConversation: boolean;
  readonly apply: UseApply;
  readonly setContextIndex: (index: number) => void;
  /** The pointer let go of the slider: the preview of where it stopped is asked for now. */
  readonly commitContext: () => void;
  readonly setPreset: (id: PresetId) => void;
  /** "No preset": the preset's fields leave the typed profile, and the engine's own values apply. */
  readonly clearPreset: () => void;
  readonly setVision: (on: boolean) => void;
  readonly setThinking: (id: ThinkingId) => void;
  readonly toggleRest: () => void;
  /** Stages typed edits of the Expert view; a field staged again takes the new value. */
  readonly setExpert: (edits: readonly KnobEdit[]) => void;
  /** Takes back the staged Expert edits of `fields`. */
  readonly unsetExpert: (fields: readonly string[]) => void;
  /** Stages the raw arguments (the tokens of the field). */
  readonly setArgs: (args: readonly string[]) => void;
  /** Puts the memory slider at `tokens` per slot and stages it; nothing is saved. */
  readonly stageContext: (tokens: number) => void;
  /** The exact memory size is being typed: the text is kept, and nothing of it is staged until it is settled. */
  readonly typeContext: (text: string) => void;
  /** Takes the typed exact size over as the memory when it is a number the page accepts. */
  readonly settleContext: () => void;
  readonly setName: (text: string) => void;
  readonly setAlias: (text: string) => void;
  readonly fixMemory: () => void;
  readonly discard: () => void;
  /**
   * Saves what is staged (and restarts, when the model runs); the preview's one-time change of the
   * arguments goes with it. Resolves true when it was saved and, when asked for, restarted. `reader`
   * is the picture reader file the person chose when none was found.
   */
  readonly save: (reader?: string) => Promise<boolean>;
}

/** A small stable figure of a string, so that a changed catalog row is a changed key. */
function hashOf(text: string): string {
  let hash = 5381;
  for (let index = 0; index < text.length; index += 1) hash = ((hash << 5) + hash + text.charCodeAt(index)) | 0;
  return String(hash);
}

/** What a page of `useModelDetail` is asked not to do. */
export interface DetailOptions {
  /** `false` offers no extension: the stops end at the length the model was trained for (the setup wizard's memory step). */
  readonly extension?: boolean;
}

export function useModelDetail(row: ModelRow, options: DetailOptions = {}): ModelDetail {
  const extend = options.extension !== false;
  const key = row.key;
  const api = useApi();
  // The parts this page reads: it renders when one of them changes, not for every tick. The board and
  // the host (below) move on every tick in their power, use and clocks; the page reads their memory.
  const dashboard = useDashboard('status', 'runtime', 'models');
  const product = useAppState((state) => state.product);
  const catalogRow = useMemo(() => catalogRowOf(product, key), [product, key]);
  // What the images switch stands on: how the engine turns images on, whether the model can read them and the reader "on" loads.
  const offer = useMemo(() => product?.catalog.models.find((model) => model.key === key)?.vision ?? null, [product, key]);
  const connected = useAppState((state) => state.connection === 'connected');
  const running = connected && isRunning(dashboard, key);
  const launchMemory = running ? runningContext(dashboard, key) : null;
  // What the preview reads: the catalog row, and whether the model runs (its memory is the card's to give back).
  const phase = dashboard?.status.transition?.phase ?? null;
  // The engine words (UI8): moving the row onto another runtime is a change the preview and the
  // facts must follow, and the saved row's `fields` state no engine.
  const refreshKey = useMemo(
    () => hashOf(JSON.stringify([catalogRow, running, phase, row.engine_family, row.backend_runtime])),
    [catalogRow, running, phase, row.engine_family, row.backend_runtime],
  );

  const savedArgs = useMemo(() => argsOfRow(catalogRow?.fields ?? null), [catalogRow]);
  const baseline = useProfilePreview(key, [], refreshKey);
  // What the model file and the engine build are: the presets of the Simple view are bundles the
  // file can run (the MTP head), the thinking choice is a choice of a model that thinks, and the
  // Expert view reads its rows from the same answer. The read is taken again when the page moves
  // the row to another engine (UI8): what the file states to one build can read differently to
  // another.
  const read = useProfileFacts(key, `${row.engine_family} ${row.backend_runtime}`);
  const mtpHead = read.facts?.mtpHead ?? null;
  const thinks = read.facts?.thinks ?? null;
  const [staged, setStaged] = useState<Staged>(NOTHING_STAGED);
  // What the slider may write past the trained length is the saved row's offer: the stops stay where
  // they are while the person drags, whatever a preview of the staged edits says of the row.
  const offerBase = useMemo(() => (extend ? baseline.state.preview : withoutExtension(baseline.state.preview)), [extend, baseline.state.preview]);
  const extension = useMemo(() => extensionOf(offerBase), [offerBase]);
  const edits = useMemo(() => editsOf(staged, offerBase, mtpHead), [staged, offerBase, mtpHead]);
  const unset = useMemo(() => unsetOf(staged, offerBase), [staged, offerBase]);
  const launchDirty = edits.length > 0 || staged.args !== null || staged.clearPreset || staged.vision !== null;
  // The estimate follows the images switch before it is applied: the reader's bytes are on the card, or they are not.
  const readerBytes = offer?.reader?.bytes ?? null;
  const reader = useMemo(
    (): StagedReader | null => (staged.vision === null ? null : { on: staged.vision, ...(readerBytes === null || !staged.vision ? {} : { bytes: readerBytes }) }),
    [staged.vision, readerBytes],
  );
  const live = useProfilePreview(key, edits, refreshKey, launchDirty, staged.args, reader, unset);
  const staging = launchDirty;
  const shown = staging ? (live.state.preview ?? baseline.state.preview) : baseline.state.preview;
  // On its way, or waiting for the rest of the debounce: the figures in view are for earlier edits, and Apply waits for the ones that are.
  const asking = staging ? live.state.pending : baseline.state.pending;
  const pending = asking || (staging && live.waiting);
  const error = staging ? live.state.error : baseline.state.error;
  const baselineFailed = !launchDirty && baseline.state.preview === null && baseline.state.error !== null && !baseline.state.pending;

  const gated = staged.args === null ? baseline.state.preview : shown;
  // What the controls read as their value: the staged preview once an Expert edit is in, else what is saved.
  const reading = Object.keys(staged.expert).length > 0 ? shown : baseline.state.preview;
  // The longest memory one slot can use: the slider offers nothing past it. That is what the row is
  // set up for, or the end of the extension the library offers for the model, whichever is longer.
  const modelMax = ceilingWith(shown ?? baseline.state.preview, extension);
  const offered = useMemo(() => extension?.stops.map((stop) => stop.tokens) ?? [], [extension]);
  const shownNow = useMemo(
    () => shownOf({ row, baseline: baseline.state.preview, gated, reading, staged, offer, launchMemory, mtpHead, ceiling: modelMax, offered }),
    [row, baseline.state.preview, gated, reading, staged, offer, launchMemory, mtpHead, modelMax, offered],
  );
  const { shownContext, contextIndex, preset } = shownNow;
  // A step of the slider works these out again; a section that reads one of them sees a change only when it is one.
  const stops = useKept(shownNow.stops);
  const contextAvailability = useKept(shownNow.contextAvailability);
  const vision = useKept(shownNow.vision);
  const thinking = useKept(shownNow.thinking);
  const reach = reachOf(baseline.state.preview) ?? reachOf(shown);

  const saved = useMemo(() => savedIdentity(key, catalogRow, row), [key, catalogRow, row]);
  const book = useMemo(() => bookOf(dashboard, product), [dashboard, product]);
  const served = book.rows.find((candidate) => candidate.key === key)?.served ?? null;
  const identity = useMemo(
    () => identityOf({ nameText: staged.nameText, aliasText: staged.aliasText, saved, self: { key, served }, book }),
    [staged.nameText, staged.aliasText, saved, key, served, book],
  );
  const ceiling = ceilingOf(modelMax, slotFactor(row));
  const exact = exactEntryOf({ draft: staged.contextText, shown: shownContext, max: ceiling, known: modelMax !== null });
  const held = exact.open || identity.aliasProblem !== null;
  const restarts = launchDirty || identity.alias !== null;
  const dirty = launchDirty || identity.name !== null || identity.alias !== null || held;

  // The served need is the saved row's; a staged edit is the launch the preview's own fit judged
  // (`preview_fit`, the daemon's rule for the same row), so every step of the memory slider of a
  // launch the estimate says nothing about (experts in system memory) is judged, not only the saved one.
  const plan = useMemo(() => needOf(staging, shown, row), [staging, shown, row]);
  // What is in use is read off the live dashboard, so the rail follows the card while the page is open,
  // and from the same figures the sidebar meter reads (`gpuMemoryOf`, the host's use): one value a figure.
  const meter = useSharedState((state) => (state.dashboard === null ? null : gpuMemoryOf(state.dashboard)));
  const card = running ? meter : null;
  const cardUsedMib = card?.usedMib ?? null;
  const cardModelMib = card?.modelMib ?? null;
  const others = meter?.othersMib ?? null;
  // The host's memory in use is not read here: it moves at every poll of a live daemon, and a page that
  // read it would draw for each. The panel that draws it subscribes to it (`useRam`), from `ramBase`.
  const hostTotal = useAppState((state) => state.dashboard?.host?.memory_total_mib ?? null);
  const rail = useKept(
    useMemo(
      () =>
        shown === null
          ? null
          : cardRailOf(shown, {
              plan,
              card: cardUsedMib === null || cardModelMib === null ? null : { usedMib: cardUsedMib, modelMib: cardModelMib },
              staging,
              others,
            }),
      [shown, plan, cardUsedMib, cardModelMib, staging, others],
    ),
  );
  const ramBase = useKept(useMemo(() => (shown === null ? null : ramBaseOf(shown, plan, running, hostTotal)), [shown, plan, running, hostTotal]));
  // The options the page draws, as candidate launches of the same row: each is what is staged, with
  // that option's knobs in place of the staged ones. The shell prices the whole list in one read.
  const candidates = useMemo(
    () => costCandidates({ preview: gated, edits, mtpHead, facts: read.facts, llama: row.engine_family === 'llama-cpp' }),
    [gated, edits, mtpHead, read.facts, row.engine_family],
  );
  const costs = useOptionCosts(key, candidates, refreshKey, api.costs !== undefined);
  const memoryFix = useMemoryFix({
    modelKey: key,
    // The verdict in view is for earlier edits until the estimate of these has come (the wait of the debounce too): no way out is offered from it.
    nofit: !pending && rail?.verdict.kind === 'nofit',
    context: shownContext,
    stops,
    // What is staged besides the memory: the memory's own edits (the rope fields, the cache window) are the fix's to make.
    others: editsOf({ ...staged, context: null }, offerBase, mtpHead),
    saved: offerBase,
    refreshKey,
  });

  const discard = useCallback(() => {
    setStaged(NOTHING_STAGED);
  }, []);
  // What was applied is in the catalog now: everything staged goes, except an images switch that did not go through, which stays to be tried again.
  const applied = useCallback((keepImages: boolean) => {
    setStaged((before) => (keepImages ? { ...NOTHING_STAGED, vision: before.vision } : NOTHING_STAGED));
  }, []);
  const apply = useApply(applied);
  const clearPhase = apply.clear;

  // A memory staged by the slider (or a recipe) is the page's memory: what was being typed is done with.
  const change = useCallback(
    (next: Partial<Staged>) => {
      clearPhase();
      setStaged((before) => ({ ...before, ...(next.context === undefined ? {} : { contextText: null }), ...next }));
    },
    [clearPhase],
  );

  const patch = useCallback(
    (next: (before: Staged) => Partial<Staged>) => {
      clearPhase();
      setStaged((before) => ({ ...before, ...next(before) }));
    },
    [clearPhase],
  );

  // The functions below are the same ones for the whole life of the page, whatever a step of the slider changes.
  const save = useStable(async (file?: string): Promise<boolean> => {
    if (catalogRow === null || held || (launchDirty && shown === null)) return false;
    const lift = launchDirty ? (shown?.lift_required ?? null) : null;
    const leaving = [...(staged.clearPreset ? PRESET_FIELDS : []), ...unset];
    const fields = fieldsFor({ row, catalog: catalogRow, catalogContext: shown?.catalog_context ?? null, edits, lift, args: staged.args, unset: leaving, names: identity });
    const images = staged.vision === null ? null : { on: staged.vision, ...(file === undefined ? {} : { file }), fetch: vision.fetch, looks: vision.looks };
    return apply.apply({ key, name: identity.nameShown, fields, restart: running && restarts, nameOnly: !restarts, vision: images });
  });
  const setters = useStagedSetters({
    change,
    patch,
    clear: clearPhase,
    discard,
    stops,
    readsImages: vision.reads,
    savedArgs,
    ceiling,
    placeRest: staged.placeRest,
    memoryFix,
  });
  const followers = useMemo(() => followersOf(shown), [shown]);
  const restart = useKept(restartOf(connected ? dashboard : null, key));
  const upgrade = useKept(row.availability === 'archived' ? null : upgradeOf(product?.pairs.lists ?? [], row));

  return {
    row,
    name: saved.name,
    running,
    runningContext: launchMemory,
    stops,
    contextIndex,
    contextAvailability,
    followers,
    memoryNote: memoryNoteOf(answeringFor(shown, shownContext), shownContext),
    baseline: baseline.state.preview,
    reach,
    extension,
    extended: reach !== null && shown?.max_context?.widened_by_rope_scaling === true && (shownContext ?? 0) > reach.trained_tokens,
    gated,
    shown,
    rail,
    ramBase,
    pending,
    error,
    baselineFailed,
    staged,
    placeRest: staged.placeRest,
    stagedArgs: staged.args,
    edits,
    unset,
    dirty,
    launchDirty,
    held,
    restarts,
    exact,
    identity,
    savedArgs,
    previewsArgs: api.expert !== undefined,
    factsKnown: read.known,
    facts: read.facts,
    mtpHead,
    // While the model runs, what its engine runs with, not what the row would start with now.
    draftLayers: running ? (dashboard?.status.draft_layers ?? false) : (read.facts?.draftLayers ?? false),
    upgrade,
    thinks,
    preset,
    vision,
    thinking,
    costs,
    memoryFix,
    restart,
    savesConversation: savesConversation(product),
    apply,
    commitContext: live.flush,
    ...setters,
    save,
  };
}
