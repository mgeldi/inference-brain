// The picture reader of a model as the product service says it (`ModelSummary.vision`, a
// `VisionOffer` of `src/product/types.rs`): how the engine turns images on, whether the model can
// read them and the reader "on" loads. The model page draws its "Understand images" row from this
// and from `vision` of the daemon's `/models` row (whether the default launch reads images now).
// The reader is tolerant like `tolerant.ts`: a key that is missing reads as its default, a word this
// build does not know reads as `unknown`, and an offer that does not read at all is no offer.
import { z } from 'zod';

import { flag, maybe, word } from './tolerant';

/** How an engine turns images on (`VisionSwitchWord`): a reader file, a flag of the arguments, its own decision, or not at all. */
export const VISION_SWITCHES = ['projector', 'flag', 'own', 'none'] as const;

/**
 * The reader file "on" loads: its size when known, whether it is on this PC, whether the engine
 * starts it with the first picture and holds no GPU memory otherwise (`on_demand`: Strata, one
 * request at a time), and whether a helper program beside the engine runs it on the processor, which
 * takes no GPU memory at all (`on_processor`: Edge0). A service that does not say reads as a reader
 * that stands on the card.
 */
const ReaderSchema = z.object({ bytes: maybe(z.number()), here: flag, on_demand: flag, on_processor: flag });

export const VisionOfferSchema = z.object({
  switch: word(VISION_SWITCHES),
  /** Whether the model reads images at all: `null` when that is not known. */
  can: maybe(z.boolean()),
  reader: maybe(ReaderSchema),
});

export type VisionOffer = z.output<typeof VisionOfferSchema>;

/** `ModelSummary.vision`: absent where the service has not worked it out, and an offer that does not read, are `null`. */
export const SummaryVisionSchema = maybe(VisionOfferSchema).catch(null);

/** What the staged switch asks the preview to count (`StagedReader` of `desktop/preview_reader.rs`). */
export interface StagedReader {
  readonly on: boolean;
  /** The reader's size when the window knows it. */
  readonly bytes?: number;
}
