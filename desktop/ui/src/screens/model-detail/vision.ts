// What the "Understand images" row of the model page stands on and shows, worked out from the two
// facts the service gives: whether the row's launch reads images now (`vision` of the daemon's
// `/models` row) and what the images switch stands on (`vision` of the product's model summary: how
// the engine turns images on, whether the model can read them, the reader "on" loads). Pure, so that
// a test reads every state of the table in both languages.
//
// A model that can read images has a working switch, on and off: "on" is the one action that fetches
// the picture reader when it is missing, and the restart follows. Only an engine that cannot, one
// that decides by itself, and a model that cannot have none, and the row says which in its words.
import type { VisionOffer } from '../../api';

/** The line under the switch: its key under `modelDetail.vision`. */
export type VisionLine =
  | 'on'
  | 'onDemand'
  | 'description'
  | 'off'
  | 'offDemand'
  | 'offFetch'
  | 'offFetchDemand'
  | 'offSearch'
  | 'offFlag'
  | 'notCapable'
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
  /** The reader's size for the estimate: what the card holds when images are on; `null` when not known. */
  readonly reader: number | null;
}

const WITHOUT_SWITCH = { hasSwitch: false, reads: false, on: false, size: null, fetch: null, reader: null } as const;

/**
 * The line of a switched-off row: the reader that is here, one to fetch, or one to look for. A reader
 * the engine starts on demand holds no GPU memory between pictures, so its lines name no memory figure.
 */
function offLine(offer: VisionOffer, size: number | null): VisionLine {
  if (offer.switch === 'flag') return offer.can === null ? 'offFlag' : 'description';
  const reader = offer.reader;
  if (reader?.here === true) return reader.on_demand ? 'offDemand' : size === null ? 'description' : 'off';
  if (reader === null || size === null) return 'offSearch';
  return reader.on_demand ? 'offFetchDemand' : 'offFetch';
}

/** The line of a row whose images are on. */
function onLine(offer: VisionOffer, size: number | null): VisionLine {
  if (offer.reader?.on_demand === true) return 'onDemand';
  return size === null ? 'description' : 'on';
}

/**
 * The row's state. `reads` is `vision` of the `/models` row (`null` where the engine decides or the
 * launch does not resolve), `offer` the summary's `vision` (`null` where the service says none) and
 * `staged` the choice made on the page and not applied (`null` for none).
 */
export function visionOf(reads: boolean | null, offer: VisionOffer | null, staged: boolean | null): VisionState {
  if (offer === null || offer.switch === 'own' || offer.switch === 'unknown') return { ...WITHOUT_SWITCH, line: 'absent' };
  if (offer.switch === 'none') return { ...WITHOUT_SWITCH, line: 'engineNone' };
  const size = offer.reader?.bytes ?? null;
  if (reads !== true && offer.can === false && offer.reader === null) return { ...WITHOUT_SWITCH, line: 'notCapable' };
  const saved = reads === true;
  const on = staged ?? saved;
  const fetches = offer.reader !== null && !offer.reader.here;
  return {
    hasSwitch: true,
    reads: saved,
    on,
    line: on ? onLine(offer, size) : offLine(offer, size),
    size,
    fetch: on && !saved && fetches ? size : null,
    reader: size,
  };
}
