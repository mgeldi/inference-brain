// What the first step says about this PC, worked out from the product snapshot's hardware read:
// the card, its driver, the system memory and, on Windows, whether WSL2 is there (only one engine
// needs it). Nothing is measured or guessed here: a fact the snapshot does not carry is left out
// (it carries no free disk space, so the step says nothing of it). Pure, no words.
import type { ProductSnapshot } from '../../api';
import { BYTES_PER_GIB, MIB_PER_GIB } from '../../lib/size';

type Hardware = ProductSnapshot['hardware'];

/** The name the product service gives the Windows subsystem tool it looks for on `PATH`. */
export const WSL_TOOL = 'wsl';

export interface PcFacts {
  /** The first card the probe found, with its memory in GB when it read it. */
  readonly gpu: { readonly name: string; readonly gb: number | null } | null;
  readonly driver: string | null;
  readonly ramGb: number | null;
  /** `null` off Windows, where the question does not arise. */
  readonly wsl: 'found' | 'missing' | null;
}

export function pcFactsOf(hardware: Hardware): PcFacts {
  const card = hardware.gpu[0];
  return {
    gpu: card === undefined ? null : { name: card.name, gb: card.memory_mib === null ? null : card.memory_mib / MIB_PER_GIB },
    driver: card?.driver ?? null,
    ramGb: hardware.memory_bytes === null ? null : hardware.memory_bytes / BYTES_PER_GIB,
    wsl: hardware.os === 'windows' ? (hardware.tools.some((tool) => tool.name === WSL_TOOL) ? 'found' : 'missing') : null,
  };
}
