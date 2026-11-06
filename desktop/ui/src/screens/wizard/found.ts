// What the scan found, sorted into what the wizard can do with it. Nothing is copied or moved by
// any of it: a models folder is a place to choose a file from, a program is an engine that can be
// adopted where it stands. The scan lists folders, not files, so a find says how many models are
// in it and no more. Pure, no words.
import type { FoundInstall } from '../../api/setup';

export type FoundKind = FoundInstall['kind'];

/** The finds that hold model files, whichever program wrote them. */
const MODEL_KINDS: readonly FoundKind[] = ['lm-studio-models', 'huggingface-cache'];
/** The finds that are an engine. */
const PROGRAM_KINDS: readonly FoundKind[] = ['lm-studio-runtime', 'llama-server-path'];

export interface FoundRow {
  readonly kind: FoundKind;
  /** How many places of this kind (repositories of a cache, builds of a runtime). */
  readonly places: number;
  /** Model files in them. */
  readonly models: number;
  readonly bytes: number;
}

/** One row per kind that was found, in the scan's order. */
export function rowsOf(installs: readonly FoundInstall[]): readonly FoundRow[] {
  const rows: FoundRow[] = [];
  for (const install of installs) {
    if (install.kind === 'unknown') continue;
    const at = rows.findIndex((row) => row.kind === install.kind);
    const before = rows[at];
    if (before === undefined) {
      rows.push({ kind: install.kind, places: 1, models: install.model_count, bytes: install.bytes });
    } else {
      rows[at] = { ...before, places: before.places + 1, models: before.models + install.model_count, bytes: before.bytes + install.bytes };
    }
  }
  return rows;
}

export function holdsModels(kind: FoundKind): boolean {
  return MODEL_KINDS.includes(kind);
}

export function isProgram(kind: FoundKind): boolean {
  return PROGRAM_KINDS.includes(kind);
}

/** Model files found in all, for the line that tells the person where to choose from. */
export function modelsFound(installs: readonly FoundInstall[]): number {
  return installs.filter((install) => holdsModels(install.kind)).reduce((sum, install) => sum + install.model_count, 0);
}

/**
 * The engine program that can be adopted as it stands: a `llama-server` on `PATH`, whose path is the
 * program itself. A runtime of another app is a folder, and which file in it is the server is not
 * for the window to guess, so it is not offered.
 */
export function adoptableProgram(installs: readonly FoundInstall[]): FoundInstall | null {
  return installs.find((install) => install.kind === 'llama-server-path') ?? null;
}

/** A program the scan found, and the engine it is the server of. */
export interface FoundProgram {
  readonly path: string;
  readonly backend: string;
}

const LLAMA_BACKEND = 'llama-cpp';

/**
 * Every program that can be adopted as it stands, with the engine the scan says it belongs to
 * (`engine_hint`; the scan finds `llama-server` today, and says so). The wizard offers the program of
 * the chosen engine in the adopt dialog, and the others as a shortcut.
 */
export function adoptablePrograms(installs: readonly FoundInstall[]): readonly FoundProgram[] {
  return installs
    .filter((install) => install.kind === 'llama-server-path')
    .map((install) => ({ path: install.path, backend: install.engine_hint ?? LLAMA_BACKEND }));
}
