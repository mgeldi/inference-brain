import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { createFixtureApi, type FixtureApi } from '../../../api/fixtureApi';
import { FixtureKeyring, LOCKED_WORDS, keyringMode, usedNames } from '../../../api/fixtureCredentials';
import { POLICY_WORDS, RESTART_MS, editPolicy } from '../../../api/fixtureSettings';
import { parseFixtureOptions } from '../../../api/fixtureOptions';
import type { CredentialsView, ProductSnapshot } from '../../../api/types';
import { clearTariff, setTariff } from '../../energy/tariff';
import {
  DEFAULTS,
  DISK_GIB,
  GIB,
  IDLE_MINUTES,
  KEYS,
  NEXT_START_KEYS,
  RESTART_KEYS,
  credentialRows,
  diskChoices,
  setHibernation,
  withCurrent,
} from '../model';

// The writes of T-09H that Settings makes real: the pure parts of them (what the screen offers, what
// it sends, what it makes of the keyring's answer) and the fixture that stands in for the shell.

type Models = ProductSnapshot['catalog']['models'];

function model(key: string, env: readonly string[]): Models[number] {
  return { key, display_name: key, backend: 'llama.cpp', runtime_id: 'r', artifact: '', model_ref: null, context: 1, available: true, artifact_modified_ms: null, file_fault: null, fault_detail: null, vision: null, files: [], fields: { env } };
}

const OPEN: CredentialsView = {
  keyring: 'available',
  entries: [
    { name: 'huggingface-token', stored: true },
    { name: 'voice-key', stored: false },
  ],
};

describe('settings_keys_that_apply_later_say_when', () => {
  it('load_last_model is read when the daemon starts, and default_port at the next start of a model', () => {
    expect(KEYS.loadLast).toBe('load_last_model');
    expect(DEFAULTS.loadLast).toBe(false);
    expect(RESTART_KEYS.has(KEYS.loadLast)).toBe(true);
    expect(NEXT_START_KEYS.has(KEYS.port)).toBe(true);
    // The two are different promises: a port does not wait for a restart, a restart is not a model start.
    expect(RESTART_KEYS.has(KEYS.port)).toBe(false);
    expect(NEXT_START_KEYS.has(KEYS.loadLast)).toBe(false);
  });
});

describe('sleep_controls_offer_the_daemons_value_and_send_one_field', () => {
  it('offers the idle times and the disk limits, plus the value in force when it is none of them', () => {
    expect(withCurrent(IDLE_MINUTES, 10)).toEqual([5, 10, 15, 30, 60, 120]);
    expect(withCurrent(IDLE_MINUTES, 45)).toEqual([5, 10, 15, 30, 45, 60, 120]);
    expect(diskChoices(64 * GIB)).toEqual(DISK_GIB.map((gib) => gib * GIB));
    const odd = 40 * GIB + 1;
    expect(diskChoices(odd)).toContain(odd);
    expect(diskChoices(odd)).toEqual([...diskChoices(odd)].sort((a, b) => a - b));
  });

  it('counts the disk limit in GiB, 1024 to the unit, as the rail beside it does', () => {
    expect(GIB).toBe(1_073_741_824);
  });

  it('builds the control action with the changed field and no other', () => {
    expect(setHibernation({ enabled: false })).toEqual({ action: 'control', command: { action: 'set_hibernation', enabled: false } });
    expect(setHibernation({ idle_minutes: 30 })).toEqual({ action: 'control', command: { action: 'set_hibernation', idle_minutes: 30 } });
    expect(JSON.stringify(setHibernation({ max_cache_bytes: 8 * GIB }))).toBe('{"action":"control","command":{"action":"set_hibernation","max_cache_bytes":8589934592}}');
  });
});

describe('credentials_list_shows_what_the_keyring_says', () => {
  const none = new Map<string, number>();

  it('lists the Hugging Face token first, then the names models use, then what was added, each with the keyring state', () => {
    const rows = credentialRows(OPEN, new Map([['voice-key', 2]]), ['acme'], {});
    expect(rows.map((row) => [row.name, row.state, row.models])).toEqual([
      ['huggingface-token', 'stored', 0],
      ['voice-key', 'notStored', 2],
      ['acme', 'unknown', 0],
    ]);
  });

  it('knows what this session did to a name the read does not list, and lets the keyring overrule it', () => {
    const rows = credentialRows(OPEN, none, ['acme', 'old'], { acme: true, old: false, 'voice-key': true });
    expect(rows.find((row) => row.name === 'acme')?.state).toBe('stored');
    expect(rows.find((row) => row.name === 'old')?.state).toBe('notStored');
    // The keyring's own answer for a listed name wins over what the session remembers.
    expect(credentialRows(OPEN, new Map([['voice-key', 1]]), [], { 'voice-key': true }).find((row) => row.name === 'voice-key')?.state).toBe('notStored');
  });

  it('shows no state while the read is out or when it failed: nothing is known, so nothing is "not stored"', () => {
    for (const row of credentialRows(null, new Map([['voice-key', 1]]), ['acme'], { acme: true })) expect(row.state).toBe('unknown');
  });

  it('shows every name as unknown when the keyring is locked, whatever the session did', () => {
    const locked: CredentialsView = { keyring: 'unavailable', entries: [{ name: 'huggingface-token', stored: null }, { name: 'voice-key', stored: null }] };
    const rows = credentialRows(locked, new Map([['voice-key', 1]]), ['acme'], { acme: true });
    expect(rows.map((row) => [row.name, row.state])).toEqual([
      ['huggingface-token', 'unknown'],
      ['voice-key', 'unknown'],
      ['acme', 'unknown'],
    ]);
  });

  it('carries no value: a row is a name, a state word and a count', () => {
    for (const row of credentialRows(OPEN, none, [], {})) expect(Object.keys(row).sort()).toEqual(['models', 'name', 'state']);
  });
});

describe('the_fixture_keyring_answers_the_way_the_shell_does', () => {
  it('lists the Hugging Face token and every @credential name of the models, sorted, and never the gateway token', () => {
    const models = [model('a', ['K=@credential:zeta', 'L=plain']), model('b', ['K=@credential:alpha', 'M=@credential:gateway-token'])];
    expect(usedNames(models)).toEqual(['alpha', 'huggingface-token', 'zeta']);
  });

  it('tracks what a store and a remove did, and answers for no name when it is locked', () => {
    const keyring = new FixtureKeyring('open');
    const product = {} as ProductSnapshot;
    const models = [model('a', ['K=@credential:voice-key'])];
    expect(keyring.view(models)).toEqual({ keyring: 'available', entries: [{ name: 'huggingface-token', stored: true }, { name: 'voice-key', stored: false }] });
    expect(keyring.play({ action: 'store_credential', name: 'voice-key', value: 'x' }, product)?.error).toBeNull();
    expect(keyring.view(models).entries.find((entry) => entry.name === 'voice-key')?.stored).toBe(true);
    keyring.play({ action: 'remove_credential', name: 'huggingface-token' }, product);
    expect(keyring.view(models).entries.find((entry) => entry.name === 'huggingface-token')?.stored).toBe(false);
    expect(keyring.play({ action: 'refresh' }, product)).toBeNull();

    const locked = new FixtureKeyring(keyringMode('?keyring=locked'));
    expect(locked.view(models)).toEqual({ keyring: 'unavailable', entries: [{ name: 'huggingface-token', stored: null }, { name: 'voice-key', stored: null }] });
    expect(locked.play({ action: 'store_credential', name: 'voice-key', value: 'x' }, product)?.error).toBe(LOCKED_WORDS);
    expect(keyringMode('')).toBe('open');
  });

  it('never holds the value it was given', () => {
    const keyring = new FixtureKeyring('open');
    keyring.play({ action: 'store_credential', name: 'acme', value: 'ib_test_canary_credential_value_0001' }, {} as ProductSnapshot);
    expect(JSON.stringify([keyring.view([]), Object.entries(keyring)])).not.toContain('canary');
  });
});

describe('the_fixture_daemon_takes_a_hibernation_policy_the_way_the_daemon_does', () => {
  const policy = { enabled: true, idle_minutes: 10, max_contexts: 4, max_cache_bytes: 64 * GIB, unsupported_backend: 'unload' };

  it('puts in the fields the edit names and keeps the others', () => {
    const edited = editPolicy(policy, { idle_minutes: 30 });
    expect(edited.error).toBeNull();
    expect(edited.policy).toEqual({ ...policy, idle_minutes: 30 });
    expect(editPolicy(policy, { enabled: false }).policy?.enabled).toBe(false);
  });

  it('refuses in the daemons own words', () => {
    expect(editPolicy(policy, {}).error).toBe(POLICY_WORDS.empty);
    expect(editPolicy(policy, { idle_minutes: 0 }).error).toBe(POLICY_WORDS.idleMinutes);
    expect(editPolicy(policy, { max_contexts: 0 }).error).toBe(POLICY_WORDS.contexts);
    expect(editPolicy(policy, { max_cache_bytes: 0 }).error).toBe(POLICY_WORDS.cacheSize);
    expect(editPolicy(policy, { idle_minutes: 1.5 }).error).toBe(POLICY_WORDS.idleMinutes);
  });
});

describe('the_fixture_api_plays_the_new_writes', () => {
  let api: FixtureApi;

  beforeEach(async () => {
    api = await createFixtureApi(parseFixtureOptions('?scenario=sleeping'));
  });
  afterEach(() => {
    api.fixture.dispose();
    vi.useRealTimers();
  });

  async function lastJob(): Promise<{ status: string; error: string | null; result: unknown }> {
    const jobs = (await api.productSnapshot()).jobs;
    const job = jobs.at(-1);
    if (job === undefined) throw new Error('no job');
    return job;
  }

  it('shows the policy a set_hibernation wrote in the dashboard, with only the changed field different', async () => {
    const before = (await api.dashboard()).status.hibernation.policy;
    await api.dispatch(setHibernation({ idle_minutes: 30 }));

    const after = (await api.dashboard()).status.hibernation.policy;
    expect((await lastJob()).status).toBe('succeeded');
    expect(after).toEqual({ ...before, idle_minutes: 30 });
    expect(api.fixture.calls).toContain('dispatch control');
  });

  it('fails the job with the daemons words for a policy it refuses, and leaves the dashboard as it was', async () => {
    const before = (await api.dashboard()).status.hibernation.policy;
    await api.dispatch(setHibernation({ max_contexts: 0 }));

    expect(await lastJob()).toMatchObject({ status: 'failed', error: POLICY_WORDS.contexts });
    expect((await api.dashboard()).status.hibernation.policy).toEqual(before);
  });

  it('fails the job with a scripted refusal, once, and writes nothing', async () => {
    const before = (await api.dashboard()).status.hibernation.policy;
    api.fixture.refuseNext({ words: 'this supervisor is externally owned', how: 'job' });
    await api.dispatch(setHibernation({ enabled: false }));

    expect(await lastJob()).toMatchObject({ status: 'failed', error: 'this supervisor is externally owned' });
    expect((await api.dashboard()).status.hibernation.policy).toEqual(before);
    await api.dispatch(setHibernation({ enabled: false }));
    expect((await lastJob()).status).toBe('succeeded');
  });

  it('restarts the daemon: the connection goes away, comes back, and the job ends with restarted', async () => {
    vi.useFakeTimers();
    const seen: string[] = [];
    api.subscribe((event) => {
      if (event.kind === 'connection') seen.push(event.state);
    });
    const done = api.dispatch({ action: 'control', command: { action: 'restart_daemon' } });
    await vi.advanceTimersByTimeAsync(RESTART_MS);
    await done;

    expect(seen).toEqual(expect.arrayContaining(['gone', 'connected']));
    expect(seen.indexOf('gone')).toBeLessThan(seen.lastIndexOf('connected'));
    expect(await lastJob()).toMatchObject({ status: 'succeeded', result: { restarted: true } });
  });

  it('refuses a restart in the shells words, as the rejection of the command', async () => {
    api.fixture.refuseNext({ words: 'this window was opened to attach only', how: 'rejection' });

    await expect(api.dispatch({ action: 'control', command: { action: 'restart_daemon' } })).rejects.toThrow('this window was opened to attach only');
    expect(api.fixture.calls).toContain('dispatch control');
    expect(api.fixture.calls).not.toContain('daemon.start');
  });

  it('reads the credentials from the catalog and its own writes, and a store never leaves a value behind', async () => {
    expect((await api.credentials()).entries).toEqual([{ name: 'huggingface-token', stored: true }]);
    await api.dispatch({ action: 'store_credential', name: 'acme', value: 'ib_test_canary_credential_value_0001' });
    await api.dispatch({ action: 'remove_credential', name: 'huggingface-token' });

    const view = await api.credentials();
    expect(view.entries).toEqual([{ name: 'huggingface-token', stored: false }]);
    expect(JSON.stringify([view, await api.productSnapshot()])).not.toContain('canary');
  });

  it('keeps no price in the preferences: the price is the daemon\'s tariff, which starts at 0.32 EUR', async () => {
    expect(await api.prefs.get()).toMatchObject({ energy_price: null, energy_currency: 'EUR' });
    expect((await api.dashboard()).energy?.tariff).toMatchObject({ per_kwh: 0.32, currency: 'EUR' });
  });

  it('sets a price from now on: the dashboard shows it, dated now, and the one before it stays in the history', async () => {
    const before = Date.now();
    await api.dispatch(setTariff({ per_kwh: 0.4, currency: 'EUR', applies: 'from_now' }));

    expect((await lastJob()).status).toBe('succeeded');
    const tariff = (await api.dashboard()).energy?.tariff;
    expect(tariff).toMatchObject({ per_kwh: 0.4, currency: 'EUR' });
    expect(tariff?.since_ms).toBeGreaterThanOrEqual(before);
  });

  it('sets a price for the whole history: one price from the beginning, in the new currency', async () => {
    await api.dispatch(setTariff({ per_kwh: 0.25, currency: 'chf', applies: 'whole_history' }));

    expect((await lastJob()).status).toBe('succeeded');
    expect((await api.dashboard()).energy?.tariff).toEqual({ per_kwh: 0.25, currency: 'CHF', since_ms: 0 });
  });

  it('refuses a new currency from now on, and a price that is not one, in the daemons words, and changes nothing', async () => {
    const before = (await api.dashboard()).energy?.tariff;
    await api.dispatch(setTariff({ per_kwh: 0.3, currency: 'USD', applies: 'from_now' }));
    expect(await lastJob()).toMatchObject({ status: 'failed', error: 'a new currency applies to the whole history' });
    await api.dispatch(setTariff({ per_kwh: 11, currency: 'EUR', applies: 'from_now' }));
    expect(await lastJob()).toMatchObject({ status: 'failed', error: 'the price of a kilowatt hour cannot be more than 10' });
    expect((await api.dashboard()).energy?.tariff).toEqual(before);
  });

  it('removes every price: the dashboard has none, and the ledger answers without a cost', async () => {
    await api.dispatch(clearTariff());

    expect((await lastJob()).status).toBe('succeeded');
    expect((await api.dashboard()).energy?.tariff).toBeNull();
    const history = await api.energy?.history({ from_ms: Date.now() - 86_400_000, to_ms: Date.now(), step: '1h' });
    expect(history?.currency).toBeNull();
    expect(history?.totals.total_cost).toBeNull();
    expect(history?.totals.total_wh).toBeGreaterThan(0);
  });
});
