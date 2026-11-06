// "Stop the service" of Settings → Connection, as data: the control action it sends, and whether the
// button can be pressed. Pure, so that a test can read both without drawing the row.
import type { Connection } from '../../app/store';
import type { ProductAction } from '../../api/types';

/** `ControlAction::Shutdown`: the daemon and every model it runs stop; the window stays. */
export function stopAction(): ProductAction {
  return { action: 'control', command: { action: 'shutdown' } };
}

/**
 * Whether there is a service to stop. A daemon that is gone has none; one that answers late (`lost`),
 * or that the window has not heard from yet, is still presumed to run, and the daemon's own refusal
 * is what the dialog then says.
 */
export function stopOffered(connection: Connection): boolean {
  return connection !== 'gone';
}
