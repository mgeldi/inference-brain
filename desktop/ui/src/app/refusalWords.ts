// The words of a refusal of a change to the catalog, by the word the shell sent beside it
// (`catalogRefusalOf`). The sentence of the core names sockets and paths and goes to the log; the
// window says what happened and the one next step, in its language.
import { catalogRefusalOf, type CatalogRefusal } from '../api';
import type { MessageKey } from '../i18n';

const KEYS = {
  catalog_foreign: 'refusal.catalogForeign',
  catalog_file: 'refusal.catalogFile',
  daemon_silent: 'refusal.daemonSilent',
  catalog_moved: 'refusal.catalogMoved',
  catalog_missing: 'refusal.catalogMissing',
  catalog_unconfigured: 'refusal.catalogUnconfigured',
} as const satisfies Record<CatalogRefusal, MessageKey>;

/** The messages of the refusals; none of them has a placeholder. */
export type RefusalKey = (typeof KEYS)[CatalogRefusal];

/** The message that words the refusal `shell` names, or `null` when it names none. */
export function refusalKey(shell: string | null | undefined): RefusalKey | null {
  const refusal = catalogRefusalOf(shell);
  return refusal === null ? null : KEYS[refusal];
}
