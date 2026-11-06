import { describe, expect, it } from 'vitest';

import {
  KEYS,
  LIMITS,
  checkCredentialName,
  checkHook,
  checkHookUrl,
  checkSeconds,
  checkWhole,
  credentialReferences,
  hookToWire,
  hooksOf,
  joinPath,
  lastAnswer,
  packageFileName,
  publicAddress,
  splitKeys,
} from './model';

type Events = Parameters<typeof lastAnswer>[1];

function event(kind: string, message: string, at: number): Events[number] {
  return { id: at, timestamp_ms: at, kind, severity: 'info', message, model: null, pid: null, duration_ms: null };
}

describe('settings_numbers_are_checked_at_the_field', () => {
  it('reads a whole number within its limits', () => {
    expect(checkWhole(' 8081 ', LIMITS.port)).toEqual({ ok: true, value: 8081 });
    expect(checkWhole('0', LIMITS.dwell)).toEqual({ ok: true, value: 0 });
  });

  it('says what is wrong, not only that something is', () => {
    expect(checkWhole('', LIMITS.port)).toEqual({ ok: false, problem: { kind: 'empty' } });
    expect(checkWhole('80x', LIMITS.port)).toEqual({ ok: false, problem: { kind: 'whole' } });
    expect(checkWhole('6.4', LIMITS.perMinute)).toEqual({ ok: false, problem: { kind: 'whole' } });
    expect(checkWhole('1e3', LIMITS.port)).toEqual({ ok: false, problem: { kind: 'whole' } });
    expect(checkWhole('70000', LIMITS.port)).toEqual({ ok: false, problem: { kind: 'range', min: 1, max: 65_535 } });
    expect(checkWhole('0', LIMITS.maxBody)).toEqual({ ok: false, problem: { kind: 'range', min: 1, max: 128 } });
    expect(checkWhole('-1', LIMITS.dwell)).toEqual({ ok: false, problem: { kind: 'atLeast', min: 0 } });
    expect(checkWhole('99999999999999999999', LIMITS.dwell).ok).toBe(false);
  });

  it('reads a time limit in seconds, with a point or a comma, above nothing and up to the most', () => {
    expect(checkSeconds('15', 60)).toEqual({ ok: true, value: 15 });
    expect(checkSeconds('0,5', 60)).toEqual({ ok: true, value: 0.5 });
    expect(checkSeconds('0', 60).ok).toBe(false);
    expect(checkSeconds('61', 60).ok).toBe(false);
    expect(checkSeconds('1.2345', 60).ok).toBe(false);
    expect(checkSeconds('', 60)).toEqual({ ok: false, problem: { kind: 'empty' } });
  });
});

describe('settings_address_is_what_an_app_is_given', () => {
  it('names the loopback for a server that listens everywhere', () => {
    expect(publicAddress({ address: '127.0.0.1', port: 8081 })).toBe('http://127.0.0.1:8081/v1');
    expect(publicAddress({ address: '0.0.0.0', port: 9000 })).toBe('http://127.0.0.1:9000/v1');
    expect(publicAddress({ address: '::', port: 9000 })).toBe('http://127.0.0.1:9000/v1');
    expect(publicAddress({ address: '::1', port: 8081 })).toBe('http://[::1]:8081/v1');
  });
});

describe('credentials_list_shows_names_never_values', () => {
  it('takes the names the keyring accepts, and refuses the key that has its own door', () => {
    expect(checkCredentialName('acme-registry')).toBeNull();
    expect(checkCredentialName('a.b_c-1')).toBeNull();
    expect(checkCredentialName('')).toBe('empty');
    expect(checkCredentialName('   ')).toBe('empty');
    expect(checkCredentialName('has space')).toBe('chars');
    expect(checkCredentialName('...')).toBe('chars');
    expect(checkCredentialName('x'.repeat(129))).toBe('chars');
    expect(checkCredentialName('Gateway-Token')).toBe('reserved');
  });

  it('reads the names models refer to, once per model, and nothing else of the env', () => {
    const models = [
      { key: 'a', fields: { env: ['HF_TOKEN=@credential:hf-token', 'OTHER=@credential:hf-token', 'PLAIN=value'] } },
      { key: 'b', fields: { env: ['REGISTRY=@credential:acme.registry', 'HF_TOKEN=@credential:hf-token'] } },
      { key: 'c', fields: { env: 'not a list' } },
      { key: 'd', fields: {} },
    ] as unknown as Parameters<typeof credentialReferences>[0];

    expect([...credentialReferences(models)]).toEqual([
      ['hf-token', 2],
      ['acme.registry', 1],
    ]);
  });
});

describe('hooks_are_checked_the_way_the_daemon_checks_them', () => {
  it('refuses every address the daemon refuses', () => {
    const refused: [string, ReturnType<typeof checkHookUrl>][] = [
      ['', 'urlEmpty'],
      ['http://example.com/release', 'urlHost'],
      ['http://192.168.1.10:8765/release', 'urlHost'],
      ['http://0.0.0.0:8765/release', 'urlHost'],
      ['http://127.0.0.1.evil.test/release', 'urlHost'],
      ['http://localhost.evil.test/release', 'urlHost'],
      ['http://127.0.0.2:8765/release', 'urlHost'],
      ['http://user:pw@127.0.0.1:8765/release', 'urlLogin'],
      ['http://127.0.0.1@evil.test/release', 'urlLogin'],
      ['https://127.0.0.1:8765/release', 'urlScheme'],
      ['ftp://127.0.0.1/release', 'urlScheme'],
      ['127.0.0.1:8765/release', 'urlScheme'],
      ['http://127.0.0.1:0/release', 'urlPort'],
      ['http://127.0.0.1:99999/release', 'urlPort'],
      ['http://127.0.0.1:abc/release', 'urlPort'],
      ['http://[::2]:8765/release', 'urlHost'],
      ['http://127.0.0.1:8765/rel ease', 'urlSpace'],
      ['http://127.0.0.1:8765/release#frag', 'urlFragment'],
      ['http://127.0.0.1:8765#frag', 'urlFragment'],
    ];

    expect(refused.map(([url]) => [url, checkHookUrl(url)])).toEqual(refused);
  });

  it('takes the loopback, with or without a port and a path', () => {
    for (const url of ['http://127.0.0.1:8765/api/gpu/release', 'http://localhost/free', 'http://LOCALHOST:8188/free', 'http://[::1]:9000/x', 'http://127.0.0.1', 'http://127.0.0.1:8765/a?b=c']) {
      expect(checkHookUrl(url)).toBeNull();
    }
  });

  it('checks every field of a hook and builds the entry only when all are right', () => {
    const models = ['aster', 'halo'];
    const good = { name: 'lights-off', url: 'http://localhost:9000/free', timeout: '8', skip: 'halo, halo ,' };

    expect(checkHook(good, ['voice'], models)).toEqual({
      problems: {},
      unknownModels: [],
      hook: { name: 'lights-off', url: 'http://localhost:9000/free', timeoutMs: 8000, skipModels: ['halo'] },
    });
    expect(checkHook({ ...good, timeout: '' }, [], models).hook?.timeoutMs).toBe(15_000);
    const bad = checkHook({ name: 'voice', url: 'http://example.com', timeout: '90', skip: 'nope, halo' }, ['voice'], models);
    expect(bad.hook).toBeNull();
    expect(bad.problems).toEqual({ name: 'nameTaken', url: 'urlHost', timeout: 'timeout', skip: 'skip' });
    expect(bad.unknownModels).toEqual(['nope']);
    expect(checkHook({ ...good, name: 'a b' }, [], models).problems.name).toBe('name');
    expect(checkHook({ ...good, name: ' ' }, [], models).problems.name).toBe('nameEmpty');
    expect(splitKeys(' a, b,a,,')).toEqual(['a', 'b']);
  });

  it('reads the hooks of the settings and writes them back as the catalog spells them', () => {
    const voice = { name: 'voice', url: 'http://127.0.0.1:8765/x', timeout_ms: 5000, skip_models: ['m'] };
    const settings = {
      [KEYS.hooks]: [voice, { name: 'bare', url: 'http://localhost/y' }, { url: 'no name' }, 'not a table'],
    };
    const hooks = hooksOf(settings);

    expect(hooks).toEqual([
      { name: 'voice', url: 'http://127.0.0.1:8765/x', timeoutMs: 5000, skipModels: ['m'] },
      { name: 'bare', url: 'http://localhost/y', timeoutMs: 15_000, skipModels: [] },
    ]);
    expect(hooks.map(hookToWire)[0]).toEqual(voice);
    expect(hooksOf({})).toEqual([]);
  });
});

describe('hooks_show_the_last_answer_or_none', () => {
  it('reads each way the daemon words an answer', () => {
    const events: Events = [
      event('pre_start_hook', 'voice: HTTP 200 before starting aster (switch)', 100),
      event('pre_start_hook', 'idle: not running (connection refused) before starting aster (switch)', 110),
      event('pre_start_hook_failed', 'slow: no answer within 15000 ms; starting aster anyway (switch)', 120),
      event('pre_start_hook_failed', 'bad: HTTP 503; starting aster anyway (start)', 130),
      event('pre_start_hook_failed', 'odd: connection reset by peer; starting aster anyway (start)', 140),
    ];

    expect(lastAnswer('voice', events)).toEqual({ kind: 'released', status: 200, at: 100 });
    expect(lastAnswer('idle', events)).toEqual({ kind: 'notRunning', at: 110 });
    expect(lastAnswer('slow', events)).toEqual({ kind: 'timedOut', at: 120 });
    expect(lastAnswer('bad', events)).toEqual({ kind: 'refused', status: 503, at: 130 });
    expect(lastAnswer('odd', events)).toEqual({ kind: 'failed', detail: 'connection reset by peer', at: 140 });
    expect(lastAnswer('never', events)).toBeNull();
  });

  it('takes the newest answer, whatever the order of the log, and matches the whole name', () => {
    const events: Events = [
      event('pre_start_hook', 'voice-assistant: HTTP 200 before starting a (switch)', 500),
      event('pre_start_hook_failed', 'voice: no answer within 5000 ms; starting a anyway (switch)', 300),
      event('pre_start_hook', 'voice: HTTP 204 before starting a (switch)', 200),
      event('switched', 'voice: HTTP 200 before starting a (switch)', 900),
    ];

    expect(lastAnswer('voice', events)).toEqual({ kind: 'timedOut', at: 300 });
    expect(lastAnswer('voice-assistant', events)).toEqual({ kind: 'released', status: 200, at: 500 });
  });
});

describe('diagnostics_export_asks_for_a_destination_and_reports_the_path', () => {
  it('names the file by the second, so that the export never meets an old one', () => {
    expect(packageFileName(new Date(2026, 9, 31, 14, 5, 9))).toBe('inference-brain-diagnostics-20261031-140509.zip');
  });

  it('joins a folder and a file with the separator the folder uses', () => {
    expect(joinPath('/home/user/Documents', 'a.zip')).toBe('/home/user/Documents/a.zip');
    expect(joinPath('/home/user/Documents/', 'a.zip')).toBe('/home/user/Documents/a.zip');
    expect(joinPath('D:\\Reports', 'a.zip')).toBe('D:\\Reports\\a.zip');
    expect(joinPath('D:\\Reports\\', 'a.zip')).toBe('D:\\Reports\\a.zip');
  });

});
