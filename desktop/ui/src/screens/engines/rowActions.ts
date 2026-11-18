// Which actions a row offers, and which of them are held back and why. Pure: the row says what it
// is, this says what can be done to it with the actions the product service has. An action with no
// action behind it is not left out but held back with its reason, never made to look as if it worked.
import type { Build, Missing, Row, System } from './model';

export type PrimaryKind = 'install' | 'adopt' | 'setUp' | 'update' | 'repair' | 'switch' | 'test' | 'cancel';

export interface Primary {
  readonly kind: PrimaryKind;
  /** The catalog key of the reason the action is held back, or `null` when it can be done. */
  readonly reason: 'engines.reason.test' | null;
}

/** The engine whose setup is a guided manual route: vLLM on Windows, where it has no installer. */
export function isGuided(row: Missing, system: System): boolean {
  return system === 'windows' && row.backend === 'vllm' && !row.installable;
}

/** The one button of a row, or `null` when the row needs nothing. */
export function primaryOf(row: Row, system: System, installing: boolean): Primary | null {
  if (installing) return { kind: 'cancel', reason: null };
  if (row.incompatibleGpu) return null;
  if (row.kind === 'missing') {
    if (isGuided(row, system)) return { kind: 'setUp', reason: null };
    return { kind: row.installable ? 'install' : 'adopt', reason: null };
  }
  // A build of the configuration is the owner's: there is nothing to repair from here, and the row opens its panel when it is chosen.
  if (row.status === 'broken') return row.runtime.ownership === 'configured' ? null : { kind: 'repair', reason: null };
  if (row.update !== null) return { kind: 'update', reason: null };
  // The service offers a different build supported by this PC.
  if ((row.compute?.switch ?? null) !== null) return { kind: 'switch', reason: null };
  if (row.verification === 'untested' && row.runtime.ownership !== 'configured') return { kind: 'test', reason: 'engines.reason.test' };
  return null;
}

export type RollbackState = 'ready' | 'none' | 'adopted';

export interface MenuState {
  readonly rollback: RollbackState;
  /** Only an engine Inference Brain installed can be put back to an earlier version or reinstalled. */
  readonly managed: boolean;
  /** Models run on it: removing it would leave them without an engine. */
  readonly inUseBy: number;
  /** The engine is the catalog's own (a block of the configuration): Inference Brain never removes or changes it. */
  readonly configured: boolean;
}

export function menuOf(build: Build): MenuState {
  const managed = build.runtime.ownership === 'managed';
  return {
    rollback: !managed ? 'adopted' : build.previous === null ? 'none' : 'ready',
    managed,
    inUseBy: build.models,
    configured: build.runtime.ownership === 'configured',
  };
}

/** What a removal is called, and what holds it back, by the build it is asked of. */
export interface Removal {
  /** An engine of the configuration is taken out of the configuration, and the entry says so (F13). */
  readonly label: 'engines.action.remove' | 'engines.action.removeConfigured';
  /** The reason the entry is held back, or `null` when it can be done from here. */
  readonly reason: 'engines.reason.removeInUse' | null;
}

/**
 * The removal entry of a build's menu. An engine the configuration names is removable (F13): its
 * entry, never its files. A model running on it is **not** held back for such a build: the service
 * judges the whole effective catalog — the user catalog and the machine overlay included, which this
 * page does not see — and its refusal names the rows in the dialog the entry opens. A build of the
 * product is held back by the count this page can see, as it always was.
 */
export function removalOf(build: Build): Removal {
  if (build.runtime.ownership === 'configured') {
    return { label: 'engines.action.removeConfigured', reason: null };
  }
  return {
    label: 'engines.action.remove',
    reason: build.models > 0 ? 'engines.reason.removeInUse' : null,
  };
}

/** Whether a repair can be done by installing the tested version again: the program is ours and it is gone. */
export function repairByReinstall(build: Build): boolean {
  return build.runtime.ownership === 'managed' && build.health.state === 'broken' && build.health.code === 'program_missing';
}
