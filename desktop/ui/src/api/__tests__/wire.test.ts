import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

import {
  CatalogStateSchema,
  ConnectionStateSchema,
  CredentialsViewSchema,
  GatewayInfoSchema,
  NoticeSchema,
  SessionLanguageSchema,
  UiPrefsSchema,
  WindowStateSchema,
} from '../schemas';

// `wire/shell.json` is written by the Rust types of the desktop core (src/desktop/events.rs,
// dashboard.rs, prefs.rs, and the catalog state of src/product/types.rs) and compared with them by `desktop::fixture_contract_tests`. These
// schemas read it. A reader that is tolerant (a default for a word it does not know) would hide a
// word the Rust side renamed, so each test also requires that what was read is what was written.
const WIRE = resolve(import.meta.dirname, '../wire/shell.json');
const TAURI = resolve(import.meta.dirname, '../tauriApi.ts');

interface Wire {
  readonly channels: readonly string[];
  readonly connection: readonly unknown[];
  readonly window: readonly unknown[];
  readonly notices: readonly unknown[];
  readonly prefs: readonly unknown[];
  readonly session_language: readonly unknown[];
  readonly credentials: readonly unknown[];
  readonly catalog_state: readonly unknown[];
  readonly gateway: readonly unknown[];
  readonly events: readonly { readonly channel: string; readonly payload: unknown }[];
}

function wire(): Wire {
  return JSON.parse(readFileSync(WIRE, 'utf8')) as Wire;
}

describe('the words the desktop core writes', () => {
  it('connection words are the three states', () => {
    for (const word of wire().connection) {
      expect(ConnectionStateSchema.parse(word)).toBe(word);
    }
    expect(wire().connection).toEqual(['connected', 'lost', 'gone']);
  });

  it('window states read back as written', () => {
    for (const state of wire().window) {
      expect(WindowStateSchema.parse(state)).toEqual(state);
    }
  });

  it('every notice the core can send is a kind the schema knows, with its fields', () => {
    const written = wire().notices;
    for (const notice of written) {
      expect(NoticeSchema.parse(notice)).toEqual(notice);
    }
    const sent = written.map((notice) => (notice as { kind: string }).kind).sort();
    const known = NoticeSchema.options.map((option) => option.shape.kind.value).sort();
    expect(known).toEqual(sent);
  });

  it('daemon_gone keeps the reason the shell gives, and reads none when it left none', () => {
    expect(NoticeSchema.parse({ kind: 'daemon_gone', reason: 'the model server closed its port' })).toEqual({
      kind: 'daemon_gone',
      reason: 'the model server closed its port',
    });
    expect(NoticeSchema.parse({ kind: 'daemon_gone' })).toEqual({ kind: 'daemon_gone' });
  });

  it('preferences read back as written, so no word of the core is turned into a default', () => {
    for (const prefs of wire().prefs) {
      expect(UiPrefsSchema.parse(prefs)).toEqual(prefs);
    }
  });

  it('the session language is the two words a fixed language preference uses', () => {
    expect(wire().session_language.map((word) => SessionLanguageSchema.parse(word))).toEqual(['en', 'de']);
  });

  it('preferences of a newer build keep every key and default only the word they do not know', () => {
    expect(UiPrefsSchema.parse({ wizard_done: true, theme: 'sepia', ui_size: 'enormous', language: 'de' })).toEqual({
      language: 'de',
      theme: 'system',
      contrast: 'normal',
      mode: 'simple',
      models_view: 'cards',
      // The word of a new install: a file that names no order, or one this build does not know, is
      // ordered by what runs well here.
      models_sort: 'recommended',
      ui_size: 'standard',
      reduced_motion: false,
      wizard_done: true,
      energy_price: null,
      energy_currency: 'EUR',
    });
  });

  it('the electricity price reads as the core writes it: a price from 0 to 10 or none, and a currency of three capitals', () => {
    const [none, priced] = wire().prefs.map((prefs) => UiPrefsSchema.parse(prefs));
    expect(none).toMatchObject({ energy_price: null, energy_currency: 'EUR' });
    expect(priced).toMatchObject({ energy_price: 0.32, energy_currency: 'USD' });
    // A file of an older build has neither key; a value that is no price reads as none, not as a crash.
    expect(UiPrefsSchema.parse({})).toMatchObject({ energy_price: null, energy_currency: 'EUR' });
    expect(UiPrefsSchema.parse({ energy_price: 11, energy_currency: 'euro' })).toMatchObject({ energy_price: null, energy_currency: 'EUR' });
    expect(UiPrefsSchema.parse({ energy_price: -1 })).toMatchObject({ energy_price: null });
    expect(UiPrefsSchema.parse({ energy_price: 0 })).toMatchObject({ energy_price: 0 });
  });

  it('the credentials the shell answers read back as written: names and a word per name, never a value', () => {
    const views = wire().credentials;
    for (const view of views) {
      expect(CredentialsViewSchema.parse(view)).toEqual(view);
    }
    const [open, locked] = views.map((view) => CredentialsViewSchema.parse(view));
    expect(open?.keyring).toBe('available');
    expect(open?.entries).toEqual([
      { name: 'huggingface-token', stored: true },
      { name: 'voice-key', stored: false },
    ]);
    // A locked keyring knows no name: every one is unknown, not "not stored".
    expect(locked?.keyring).toBe('unavailable');
    expect(locked?.entries.every((entry) => entry.stored === null)).toBe(true);
    // The wire has no place for a value at all.
    expect(JSON.stringify(views)).not.toMatch(/value|secret/);
  });

  it('a keyring word this build does not know is read as unavailable, because then nothing is known', () => {
    expect(CredentialsViewSchema.parse({ keyring: 'half-open', entries: [{ name: 'a', stored: 'yes' }] })).toEqual({
      keyring: 'unavailable',
      entries: [{ name: 'a', stored: null }],
    });
  });

  it('the catalog state is present or missing with the path, as the product snapshot carries it', () => {
    const states = wire().catalog_state;
    for (const state of states) {
      expect(CatalogStateSchema.parse(state)).toEqual(state);
    }
    expect(states).toEqual([{ state: 'present' }, { state: 'missing', path: '/home/user/typo/inference-brain.models.toml' }]);
  });

  it('the gateway keeps the daemon key for the network flag', () => {
    const reads = wire().gateway;
    for (const read of reads) {
      expect(GatewayInfoSchema.parse(read)).toEqual(read);
    }
    const open = GatewayInfoSchema.parse(reads[1]);
    expect(open.lan_exposed).toBe(true);
    expect(open.auth).toBe('off');
  });

  it('a gateway read in camelCase would read as local only, which is why the core writes the daemon keys', () => {
    expect(
      GatewayInfoSchema.parse({ listening: true, address: '0.0.0.0', port: 1, auth: 'off', lanExposed: true })
        .lan_exposed,
    ).toBe(false);
  });

  it('the channels of the core are the events the Tauri API listens to', () => {
    const source = readFileSync(TAURI, 'utf8');
    const table = source.split('const EVENT = {')[1]?.split('} as const')[0] ?? '';
    const listened = [...table.matchAll(/^\s+\w+: '(ib:\/\/[a-z-]+)',$/gm)].map((match) => match[1]);
    // the countdown of a quit and the question before one are the shell's own events: the shell started the quit
    const shells = ['ib://quit-progress', 'ib://quit-ask'];
    expect(listened.filter((name) => name !== undefined && !shells.includes(name)).sort()).toEqual([...wire().channels].sort());
  });

  it('an event is its channel and a bare payload the window reads', () => {
    const readers: Record<string, (payload: unknown) => unknown> = {
      'ib://connection': (payload) => ConnectionStateSchema.parse(payload),
      'ib://window': (payload) => WindowStateSchema.parse(payload),
      'ib://notice': (payload) => NoticeSchema.parse(payload),
    };
    for (const { channel, payload } of wire().events) {
      const read = readers[channel];
      expect(read, channel).toBeDefined();
      expect(read?.(payload)).toEqual(payload);
    }
  });
});
