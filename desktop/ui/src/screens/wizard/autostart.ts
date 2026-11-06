// What the last step says of "Start at login", and when it asks for it. The snapshot is the truth
// (`autostart_enabled` is true only while the setting is on and the product's own entry is in place),
// so the step claims it from there and writes only when the first run's default has not been taken
// yet or the entry is missing. An explicit off is never overridden; a file the product did not make,
// and a copy from a build folder, are said and left alone. In a session that runs no autostart
// entries the entry is still written, but "now starts with the desktop session" would be false: the
// step says so and shows the line to add instead.
import type { ProductSnapshot } from '../../api';
import { type AutostartKey, type ManualStart, issueKey, refusalKey } from '../../app/autostartWords';

/** What the step reads of the snapshot. */
export type AutostartFacts = Pick<ProductSnapshot, 'autostart_enabled' | 'autostart_issue' | 'autostart_manual'>;

/** What the step shows under the values. */
export type AutostartNote =
  | { readonly kind: 'none' }
  | { readonly kind: 'pending' }
  | { readonly kind: 'on' }
  | { readonly kind: 'manual'; readonly manual: ManualStart }
  | { readonly kind: 'failed' }
  | { readonly kind: 'said'; readonly key: AutostartKey };

/** How a request of the step ended: it went through, or it was refused (with the shell's word, when it sent one). */
export type Asked = { readonly ok: true } | { readonly ok: false; readonly shell: string | null | undefined };

/**
 * Whether the step writes the entry: the setting is off and this is the first run (its default is
 * taken once, at the end of the setup), or the setting is on and the entry is missing. A setting a
 * person turned off, an entry the desktop switched off, a foreign file and a build folder are not
 * the step's to change.
 */
export function needsWrite(product: AutostartFacts, firstRun: boolean): boolean {
  if (product.autostart_enabled) return false;
  return product.autostart_issue === null ? firstRun : product.autostart_issue === 'missing';
}

/** "Starts with the session", or, where the session runs no autostart entries, what to add by hand. */
function onNote(product: AutostartFacts): AutostartNote {
  return product.autostart_manual === null ? { kind: 'on' } : { kind: 'manual', manual: product.autostart_manual };
}

/** What the step says: the answer to its own request when it made one, else what the snapshot says. */
export function noteOf(product: AutostartFacts, firstRun: boolean, asked: Asked | null): AutostartNote {
  if (asked !== null) {
    if (asked.ok) return onNote(product);
    const key = refusalKey(asked.shell);
    return key === null ? { kind: 'failed' } : { kind: 'said', key };
  }
  if (product.autostart_enabled) return onNote(product);
  if (product.autostart_issue !== null && product.autostart_issue !== 'missing') return { kind: 'said', key: issueKey(product.autostart_issue) };
  return needsWrite(product, firstRun) ? { kind: 'pending' } : { kind: 'none' };
}
