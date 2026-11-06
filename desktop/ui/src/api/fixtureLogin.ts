// The "Start at login" fact of a fixture session. `?login=entries` is the usual desktop: the session
// runs the autostart entry. The others are compositors without a session manager: nothing runs the
// entry, so the product says what to add to that compositor's own startup list (`autostart_manual`).
// The paths are synthetic.
import type { ProductSnapshot } from './types';
import type { Login } from './fixtureOptions';

const PROGRAM = '/opt/inference-brain/bin/ib';

const LINES = {
  hyprland: `exec-once = ${PROGRAM} app --autostart`,
  hyprland_lua: `hl.exec_cmd("${PROGRAM} app --autostart")`,
  sway: `exec ${PROGRAM} app --autostart`,
  niri: `spawn-at-startup "${PROGRAM}" "app" "--autostart"`,
  other: `${PROGRAM} app --autostart`,
} as const;

/** The product as the session of `login` reports it. */
export function withLogin(product: ProductSnapshot, login: Login): ProductSnapshot {
  if (login === 'entries') return product;
  return { ...product, autostart_manual: { list: login, line: LINES[login] } };
}
