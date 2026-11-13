import { describe, expect, it } from 'vitest';

import { defaultName, fallbackName, keyOfName, shownKey } from './defaultModel';

// Which model the catalog's `default_model` and `fallback_model` name: a key or an alias, resolved
// against the rows (docs/configuration.md "Model names").

const ROWS = [
  { key: 'aster-35b-a3b', alias: 'general' },
  { key: 'gale-code-24b', alias: 'coder' },
  { key: 'halo-e4b' },
  { key: 'twin-a', alias: 'shared' },
  { key: 'twin-b', alias: 'shared' },
];

describe('a name is a key or an alias', () => {
  it('a key is itself, and wins over an alias spelled the same', () => {
    expect(keyOfName('halo-e4b', ROWS)).toBe('halo-e4b');
    expect(keyOfName('gale-code-24b', [...ROWS, { key: 'other', alias: 'gale-code-24b' }])).toBe('gale-code-24b');
  });

  it('an alias is the row that has it, when exactly one does', () => {
    expect(keyOfName('coder', ROWS)).toBe('gale-code-24b');
    expect(keyOfName('shared', ROWS)).toBeNull();
  });

  it('a name no row has, and an empty name, stand for nothing', () => {
    expect(keyOfName('absent', ROWS)).toBeNull();
    expect(keyOfName('  ', ROWS)).toBeNull();
  });
});

describe('what the settings say', () => {
  it('the saved default beats the one the daemon serves, which takes over when the catalog states none', () => {
    expect(defaultName({ default_model: 'halo-e4b' }, 'aster-35b-a3b')).toBe('halo-e4b');
    expect(defaultName({}, 'aster-35b-a3b')).toBe('aster-35b-a3b');
    expect(defaultName(null, ' aster-35b-a3b ')).toBe('aster-35b-a3b');
    expect(defaultName({ default_model: '' }, '')).toBeNull();
    expect(defaultName({ default_model: 7 }, null)).toBeNull();
  });

  it('the starter catalog\'s placeholder before the first setup names no model and is never shown', () => {
    expect(defaultName({ default_model: '__setup_required__' }, '__setup_required__')).toBeNull();
    expect(defaultName({ default_model: '__setup_required__' }, 'aster-35b-a3b')).toBe('aster-35b-a3b');
    expect(shownKey(defaultName({ default_model: '__setup_required__' }, null), [])).toBeNull();
  });

  it('the fallback is the one the catalog names, else none', () => {
    expect(fallbackName({ fallback_model: 'coder' })).toBe('coder');
    expect(fallbackName({})).toBeNull();
    expect(fallbackName({ fallback_model: '' })).toBeNull();
    expect(fallbackName(null)).toBeNull();
  });

  it('a name is shown as the row\'s key, and as itself when no row has it', () => {
    expect(shownKey('coder', ROWS)).toBe('gale-code-24b');
    expect(shownKey('absent', ROWS)).toBe('absent');
    expect(shownKey(null, ROWS)).toBeNull();
  });
});
