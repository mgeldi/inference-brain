// What the loading step says is going on: the engine is there, the model's file is here (or being
// brought), and the daemon is starting the model. Read from the snapshots (the product's jobs, the
// dashboard's `startup`), so a window that was closed and opened again says the same as one that
// stayed. The window computes no time: a figure the daemon does not report is not shown. Pure.
import type { Dashboard, ModelRow, ProductSnapshot, RuntimeRegistration } from '../../api';
import type { LiveState } from '../../app/liveState';
import { downloadOf, type Download } from '../models/items';

export type PhaseState = 'done' | 'active' | 'waiting' | 'failed';

export interface EnginePhase {
  readonly kind: 'engine';
  readonly state: PhaseState;
  readonly runtime: RuntimeRegistration | null;
}

export interface FilePhase {
  readonly kind: 'file';
  readonly state: PhaseState;
  /** A download that is running, with how far it is. */
  readonly download: Download | null;
  /** The size on disk when the daemon says it. */
  readonly bytes: number | null;
}

export interface StartPhase {
  readonly kind: 'start';
  readonly state: PhaseState;
  /** How much of the model is in memory, in MiB, and how much will be, when the daemon says. */
  readonly loadedMib: number | null;
  readonly expectedMib: number | null;
  /** The daemon's own words for a start that failed; empty when it said none. */
  readonly failure: string;
}

export type Phase = EnginePhase | FilePhase | StartPhase;

/** Percent of `part` in `whole`, whole numbers, or `null` where either is not known. */
export function percentOf(part: number | null, whole: number | null): number | null {
  if (part === null || whole === null || whole <= 0) return null;
  return Math.min(100, Math.max(0, Math.round((part / whole) * 100)));
}

function startState(live: LiveState): PhaseState {
  switch (live.kind) {
    case 'ready':
    case 'sleeping':
    case 'lent':
      return 'done';
    case 'loading':
    case 'restoring':
      return 'active';
    case 'failed':
      return 'failed';
    default:
      return 'waiting';
  }
}

/**
 * The daemon answered in this window and is gone now: it stopped, or crashed, while the model was
 * loading (the start job only says the switch was accepted). Not the wait for a first answer, which
 * has no dashboard yet.
 */
export function serviceStopped(live: LiveState, dashboard: Dashboard | null): boolean {
  return live.kind === 'gone' && dashboard !== null;
}

function failureOf(dashboard: Dashboard | null): string {
  const status = dashboard?.status;
  return (status?.transition?.error ?? status?.startup?.last_error ?? '').trim();
}

/** The three phases of a setup, for the model `row` of the catalog. */
export function phasesOf(input: {
  readonly product: ProductSnapshot;
  readonly dashboard: Dashboard | null;
  readonly row: ModelRow | null;
  readonly live: LiveState;
}): readonly Phase[] {
  const { product, dashboard, row, live } = input;
  const runtimeId = product.catalog.models.find((model) => model.key === row?.key)?.runtime_id ?? null;
  const runtime = product.runtimes.find((candidate) => candidate.id === runtimeId) ?? product.runtimes[0] ?? null;
  const download = row === null ? null : downloadOf(row, product.jobs);
  const progress = dashboard?.status.startup?.progress ?? null;
  const here = row?.available === true;
  return [
    { kind: 'engine', state: runtime === null ? 'waiting' : 'done', runtime },
    { kind: 'file', state: here ? 'done' : download === null ? 'waiting' : 'active', download, bytes: row?.artifact_bytes ?? null },
    {
      kind: 'start',
      state: startState(live),
      loadedMib: progress?.vram_mib ?? null,
      expectedMib: progress?.expected_mib ?? null,
      failure: live.kind === 'failed' ? failureOf(dashboard) : '',
    },
  ];
}
