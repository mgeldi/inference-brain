// What the plan dialog is asked with for a row: which install it is, and the registration it
// updates. Pure: no React, no words.
//
// Every install of a build row updates that build's own registration, whatever id the plan names.
// An engine can have several registrations (one beside a block of the catalog's own, and the
// engine's own id), and an update, a repair, a reinstall or a switch is a revision of the build
// the person asked from: its models keep running on it. An engine that is not there is installed
// under the plan's own id.
import type { BuildSwitch } from '../../api/engines';
import type { Row } from './model';
import type { Intent, PlanRequest } from './PlanDialog';

/** The request for `row`, with the engine's shown name. `switchTo` is the build a switch goes to. */
export function requestOf(intent: Intent, row: Row, engine: string, switchTo?: BuildSwitch): PlanRequest {
  const chosen = switchTo === undefined ? {} : { switchTo };
  if (row.kind === 'build') {
    return {
      intent,
      backend: row.runtime.backend,
      engine,
      rowKey: row.key,
      offer: intent === 'update' && row.update?.kind === 'offer' ? row.update.newer : null,
      current: row.runtime.version,
      runtime: row.runtime.id,
      ...chosen,
    };
  }
  return { intent, backend: row.backend, engine, rowKey: row.key, offer: null, current: null, runtime: null, ...chosen };
}
