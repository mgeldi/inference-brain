// The keyring of the fixture (T-09H): which of the credentials the product uses it holds, by name,
// and never a value. `credentials()` answers what the shell's read answers (the Hugging Face token
// and every `@credential:name` of the catalog's models, sorted); `store_credential` and
// `remove_credential` move the stored flag, so the section sees what its own writes did. The value
// of a store is never read here. Fixture-only: nothing here is in the production bundle.
//
// Option (read from the page's query string):
//   ?keyring=locked   a keyring that waits for its owner: it answers for no name and refuses a write
import type { ActionEffect } from './fixtureActions';
import type { CredentialsView, ProductAction, ProductSnapshot } from './types';

const HUGGING_FACE = 'huggingface-token';
/** The gateway token has its own door and is never listed. */
const GATEWAY_TOKEN = 'gateway-token';
const MARKER = /@credential:([A-Za-z0-9._-]{1,128})/g;

/** The words of a locked keyring's refusal. */
export const LOCKED_WORDS = 'The system keyring is locked.';

export type KeyringMode = 'open' | 'locked';

/** The keyring of a query string; anything but `locked` is open. */
export function keyringMode(search: string): KeyringMode {
  return new URLSearchParams(search).get('keyring') === 'locked' ? 'locked' : 'open';
}

/** The names the product uses: the Hugging Face token, then every `@credential:name` of a model's `env`, sorted. */
export function usedNames(models: ProductSnapshot['catalog']['models']): readonly string[] {
  const names = new Set<string>([HUGGING_FACE]);
  for (const model of models) {
    const env = model.fields.env;
    if (!Array.isArray(env)) continue;
    for (const entry of env) {
      if (typeof entry !== 'string') continue;
      for (const match of entry.matchAll(MARKER)) {
        if (match[1] !== undefined) names.add(match[1]);
      }
    }
  }
  names.delete(GATEWAY_TOKEN);
  return [...names].sort();
}

export class FixtureKeyring {
  /** The names that hold a value; the Hugging Face token starts stored, so the section has a "Stored" to show. */
  private readonly stored = new Set<string>([HUGGING_FACE]);

  constructor(private readonly mode: KeyringMode) {}

  /** What the shell's `credentials` command answers. */
  view(models: ProductSnapshot['catalog']['models']): CredentialsView {
    const names = usedNames(models);
    if (this.mode === 'locked') return { keyring: 'unavailable', entries: names.map((name) => ({ name, stored: null })) };
    return { keyring: 'available', entries: names.map((name) => ({ name, stored: this.stored.has(name) })) };
  }

  /** The effect of a credential action, or `null` for any other action. The value of a store is not looked at. */
  play(action: ProductAction, product: ProductSnapshot): ActionEffect | null {
    if (action.action !== 'store_credential' && action.action !== 'remove_credential') return null;
    if (this.mode === 'locked') return { product, result: null, error: LOCKED_WORDS };
    if (action.action === 'store_credential') this.stored.add(action.name);
    else this.stored.delete(action.name);
    return { product, result: { credential: action.name }, error: null };
  }
}
