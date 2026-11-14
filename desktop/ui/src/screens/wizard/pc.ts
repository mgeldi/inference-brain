// What the first step says about this PC, worked out from the product snapshot's hardware read: the
// card, its driver and the system memory. Whether WSL2 is set up comes from the engine facts instead
// (`wslOf`): the guided setup of an engine that runs only in WSL2 here detects it with `wsl.exe`. The
// hardware read lists no WSL tool, so a row read from it said "Not set up" on every Windows PC.
// Nothing is measured or guessed here: a fact the snapshot does not carry is left out (it carries no
// free disk space, so the step says nothing of it). Pure, no words.
import type { ProductSnapshot } from '../../api';
import type { EngineFacts } from '../../api/engines';
import { BYTES_PER_GIB, MIB_PER_GIB } from '../../lib/size';

type Hardware = ProductSnapshot['hardware'];

/** The id of the guided step that sets WSL2 up (`product::engine_facts::guided`). */
export const WSL_STEP = 'wsl';

export interface PcFacts {
  /** The first card the probe found, with its memory in GB when it read it. */
  readonly gpu: { readonly name: string; readonly gb: number | null } | null;
  readonly driver: string | null;
  readonly ramGb: number | null;
}

export function pcFactsOf(hardware: Hardware): PcFacts {
  const card = hardware.gpu[0];
  return {
    gpu: card === undefined ? null : { name: card.name, gb: card.memory_mib === null ? null : card.memory_mib / MIB_PER_GIB },
    driver: card?.driver ?? null,
    ramGb: hardware.memory_bytes === null ? null : hardware.memory_bytes / BYTES_PER_GIB,
  };
}

/** WSL2 as the engines that need it here see it: set up (with what was found) or not, and which engines. */
export interface WslFact {
  readonly done: boolean;
  /** What the step found (`WSL 2.6 with Ubuntu 24.04`), for one that is done. */
  readonly found: string | null;
  /** The engines whose guided setup has the step, in the facts' order. */
  readonly backends: readonly string[];
}

/**
 * The WSL2 step of the guided setups of the engines that are not `installed`. `null` when no engine on
 * this PC needs WSL2 (an installed one runs as it is, vLLM natively on Windows), or the facts are not
 * read (an older shell, a daemon that does not answer): the step then has no row, never one that says
 * "Not set up" for a check nobody ran, or one only needed for an engine that is already here.
 */
export function wslOf(facts: EngineFacts | null, installed: ReadonlySet<string> = new Set()): WslFact | null {
  const needing = (facts?.backends ?? []).flatMap((backend) => {
    // An engine that is installed already runs without it (vLLM natively on Windows): it needs no WSL2.
    if (installed.has(backend.backend)) return [];
    // Nor one the product installs natively before it is here: the daemon says where it runs
    // (`runs_on` "CUDA 13.2" for vLLM on Windows) and keeps the WSL2 route only as a manual fallback.
    if (!backend.runs_on.includes('WSL2')) return [];
    const step = backend.guided?.steps.find((candidate) => candidate.id === WSL_STEP);
    return step === undefined ? [] : [{ backend: backend.backend, step }];
  });
  if (needing.length === 0) return null;
  const done = needing.find((entry) => entry.step.done);
  return { done: done !== undefined, found: done?.step.found ?? null, backends: needing.map((entry) => entry.backend) };
}
