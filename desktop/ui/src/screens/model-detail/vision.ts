// What the "Understand images" row of the model page stands on and shows, worked out from the two
// facts the service gives: whether the row's launch reads images now (`vision` of the daemon's
// `/models` row) and what the images switch stands on (`vision` of the product's model summary: how
// the engine turns images on, whether the model can read them, the reader "on" loads). Pure, so that
// a test reads every state of the table in both languages.
//
// A model that can read images has a working switch, on and off: "on" is the one action that looks for
// and fetches the picture reader when it is missing, and the restart follows. Only an engine that cannot
// (PolyStrata) and one that decides by itself have none, and the row says which in its words. A row the
// product's summary does not list (no offer) is read from its engine where the engine is known, and says
// nothing it cannot know where it is not.
//
// Where the picture reader runs decides which words the lines use: on the card (llama.cpp), started with
// the first picture (Strata), or on the processor by a helper program beside the engine (Edge0), which
// takes no GPU memory and names no figure of it.
import type { VisionOffer } from '../../api';

/** The line under the switch: its key under `modelDetail.vision`. */
export type VisionLine =
  | 'on'
  | 'onDemand'
  | 'onProcessor'
  | 'description'
  | 'off'
  | 'offDemand'
  | 'offProcessor'
  | 'offFetch'
  | 'offFetchDemand'
  | 'offFetchProcessor'
  | 'offSearch'
  | 'offFlag'
  | 'unknown'
  | 'engineNone'
  | 'absent';

export interface VisionState {
  /** Whether the row has a switch at all. */
  readonly hasSwitch: boolean;
  /** What the launch does now. */
  readonly reads: boolean;
  /** What the switch shows: the staged choice, else what the launch does. */
  readonly on: boolean;
  readonly line: VisionLine;
  /** The reader's size, for the lines that name it. */
  readonly size: number | null;
  /** The size of the reader that switching on fetches, where it is known; `null` when nothing is fetched or it is looked for. */
  readonly fetch: number | null;
  /** Switching on looks for a reader nobody has named yet: the page says so until the job reports bytes. */
  readonly looks: boolean;
  /** The reader's size for the estimate: what the card holds when images are on; `null` when not known. */
  readonly reader: number | null;
}

const WITHOUT_SWITCH = { hasSwitch: false, reads: false, on: false, size: null, fetch: null, looks: false, reader: null } as const;

/**
 * The line of a switched-off row: the reader that is here, one to fetch, or one to look for. A reader
 * the engine starts on demand holds no GPU memory between pictures, and one that runs on the processor
 * holds none at all, so their lines name no memory figure.
 */
function offLine(offer: VisionOffer, size: number | null): VisionLine {
  if (offer.switch === 'flag') return offer.can === null ? 'offFlag' : 'description';
  const reader = offer.reader;
  if (reader?.here === true) return reader.on_processor ? 'offProcessor' : reader.on_demand ? 'offDemand' : size === null ? 'description' : 'off';
  if (reader === null || size === null) return 'offSearch';
  return reader.on_processor ? 'offFetchProcessor' : reader.on_demand ? 'offFetchDemand' : 'offFetch';
}

/** The line of a row whose images are on. */
function onLine(offer: VisionOffer, size: number | null): VisionLine {
  if (offer.reader?.on_processor === true) return 'onProcessor';
  if (offer.reader?.on_demand === true) return 'onDemand';
  return size === null ? 'description' : 'on';
}

/**
 * How each engine turns images on, by the `backend_kind` of a row (`BackendKind::capabilities().vision`
 * of the library): what the page falls back on for a row the product's summary does not list.
 */
const SWITCH_OF_KIND: Readonly<Record<string, VisionOffer['switch']>> = {
  'llama-cpp': 'projector',
  strata: 'projector',
  ninfer: 'flag',
  basalt: 'flag',
  vllm: 'own',
  freetoken: 'own',
  edge0: 'projector',
  polystrata: 'none',
};

/** The engines whose picture reader is a helper program that runs on the processor and takes no GPU memory (`reader_on_processor` of the library). */
const READER_ON_PROCESSOR: ReadonlySet<string> = new Set(['edge0']);

/**
 * A row the summary does not list (`offer` is `null`) and whose engine does not decide by itself: the
 * switch reflects what the launch does and works (`set_vision` takes the key), and the line is the
 * neutral one, or, for an engine whose reader runs on the processor, the one that says so (it holds for
 * every row of that engine, and "takes extra GPU memory" would not). Where the launch says nothing
 * either (`reads` is `null`: an older daemon, a launch that does not resolve) nothing is claimed: no
 * switch, and the line says the engine does not say.
 */
function withoutOffer(reads: boolean | null, staged: boolean | null, kind: string): VisionState {
  if (reads === null) return { ...WITHOUT_SWITCH, line: 'unknown' };
  const on = staged ?? reads;
  const line = READER_ON_PROCESSOR.has(kind) ? (on ? 'onProcessor' : 'offProcessor') : 'description';
  return { hasSwitch: true, reads, on, line, size: null, fetch: null, looks: on && !reads, reader: null };
}

/**
 * The row's state. `reads` is `vision` of the `/models` row (`null` where the engine decides or the
 * launch does not resolve), `offer` the summary's `vision` (`null` where the service says none),
 * `staged` the choice made on the page and not applied (`null` for none) and `kind` the row's
 * `backend_kind`, which decides for a row with no offer.
 */
export function visionOf(reads: boolean | null, offer: VisionOffer | null, staged: boolean | null, kind = ''): VisionState {
  const word = offer?.switch ?? SWITCH_OF_KIND[kind];
  if (word === 'own' || word === 'unknown') return { ...WITHOUT_SWITCH, line: 'absent' };
  if (word === 'none') return { ...WITHOUT_SWITCH, line: 'engineNone' };
  if (offer === null) return withoutOffer(reads, staged, kind);
  const size = offer.reader?.bytes ?? null;
  const saved = reads === true;
  const on = staged ?? saved;
  const reader = offer.reader;
  const coming = on && !saved && offer.switch === 'projector' && !(reader?.here ?? false);
  return {
    hasSwitch: true,
    reads: saved,
    on,
    line: on ? onLine(offer, size) : offLine(offer, size),
    size,
    fetch: coming && size !== null ? size : null,
    looks: coming && size === null,
    reader: size,
  };
}
