import { beforeEach, describe, expect, it, vi } from 'vitest';

import { cancelAction, estimateAction, startAction } from '../contextProbe';
import { exportDiagnosticsAction } from '../diagnostics';
import { hookToWire } from '../../screens/settings/model';

// The parity sweep of T-05D (M4 Task 30), front-end half of the shared contract. The Rust half is
// `src/desktop/parity_tests.rs`: it writes the same JSON literals below into the real core and the
// fake daemon. Here the Tauri API is asked for each O-001 action and must send exactly that JSON to
// the shell's command, and a real window (the Tauri API) must leave out every slice the daemon cannot
// answer yet, so the screens say what they cannot tell instead of a fixture answering for the daemon.

const invoke = vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>();
vi.mock('@tauri-apps/api/core', () => ({ invoke: (command: string, args?: Record<string, unknown>) => invoke(command, args) }));
vi.mock('@tauri-apps/api/event', () => ({ listen: () => Promise.resolve(() => undefined) }));

beforeEach(() => {
  invoke.mockReset();
  invoke.mockResolvedValue('job-1');
});

async function tauri() {
  const { createTauriApi } = await import('../tauriApi');
  return createTauriApi();
}

/** The `action` the shell was handed by the last `product_dispatch`. */
function dispatched(): unknown {
  const [command, args] = invoke.mock.lastCall ?? [];
  expect(command).toBe('product_dispatch');
  return args?.action;
}

describe('the actions of O-001 leave the window as the JSON the Rust tests read', () => {
  it('the context probe sends its three typed actions, with the preset, and no route', async () => {
    const api = await tauri();

    await api.dispatch(estimateAction('first-model', 'fast'));
    expect(dispatched()).toEqual({
      action: 'control',
      command: { action: 'context_probe', op: 'estimate', model: 'first-model', preset: 'fast' },
    });
    await api.dispatch(startAction('first-model', 'fast', 'quick'));
    expect(dispatched()).toEqual({
      action: 'control',
      command: { action: 'context_probe', op: 'start', model: 'first-model', preset: 'fast', depth: 'quick' },
    });
    await api.dispatch(cancelAction());
    expect(dispatched()).toEqual({ action: 'control', command: { action: 'context_probe', op: 'cancel' } });
  });

  it('a hook and the sidecar are settings written into the catalog', async () => {
    const api = await tauri();
    const hook = hookToWire({ name: 'image-unload', url: 'http://localhost:8188/free', timeoutMs: 15_000, skipModels: ['beta'] });

    expect(hook).toEqual({ name: 'image-unload', url: 'http://localhost:8188/free', timeout_ms: 15_000, skip_models: ['beta'] });
    await api.dispatch({ action: 'save_settings', settings: { pre_start_hooks: [hook] } });
    expect(dispatched()).toEqual({ action: 'save_settings', settings: { pre_start_hooks: [hook] } });
    await api.dispatch({ action: 'save_settings', settings: { approval_model: 'beta', approval_preset: 'balanced', approval_port: 8092 } });
    expect(dispatched()).toEqual({ action: 'save_settings', settings: { approval_model: 'beta', approval_preset: 'balanced', approval_port: 8092 } });
    await api.dispatch({ action: 'save_settings', settings: { approval_model: null } });
    expect(dispatched()).toEqual({ action: 'save_settings', settings: { approval_model: null } });
  });

  it('the lease is taken back by the shell command, which takes no argument', async () => {
    const api = await tauri();
    invoke.mockResolvedValue(null);

    await api.lease.revoke();
    expect(invoke).toHaveBeenCalledWith('lease_revoke', undefined);
  });

  it('the energy is read from the hour of samples', async () => {
    const api = await tauri();
    invoke.mockResolvedValue({ interval_ms: 5000, generation: 3, samples: [{ t_ms: 1, power_w: 312, energy_mj: 5 }] });

    const history = await api.telemetryHistory();
    expect(invoke).toHaveBeenCalledWith('telemetry_history', undefined);
    expect(history.samples[0]).toMatchObject({ power_w: 312, energy_mj: 5 });
  });

  it('the diagnostic package and the credentials are product actions', async () => {
    const api = await tauri();

    await api.dispatch(exportDiagnosticsAction('/tmp/d.zip', { logs: true }));
    expect(dispatched()).toEqual({ action: 'export_diagnostics', destination: '/tmp/d.zip', include_request_history: false, include_logs: true });
    await api.dispatch({ action: 'store_credential', name: 'acme-registry', value: 'a value' });
    expect(dispatched()).toEqual({ action: 'store_credential', name: 'acme-registry', value: 'a value' });
    await api.dispatch({ action: 'remove_credential', name: 'acme-registry' });
    expect(dispatched()).toEqual({ action: 'remove_credential', name: 'acme-registry' });
  });
});

describe('what the daemon cannot answer yet has no slice in a real window', () => {
  it('leaves out the activity reads', async () => {
    const api = await tauri();

    // Each of these is fixture-only until the shell has a command for it (the report of Task 30 lists
    // the Rust follow-ups). When one gains a real door, this test is the reminder to move its row of
    // the parity table from "cannot tell" to "tested against the core".
    expect(api.activity).toBeUndefined();
  });

  it('answers the recipes, setup, role usage, engine and expert reads through their commands (T-09Q, T-09L, T-09J, T-09U)', async () => {
    const api = await tauri();
    expect(api.recipes).toBeDefined();
    expect(api.setup).toBeDefined();
    expect(api.roleUsage).toBeDefined();
    expect(api.engines).toBeDefined();
    expect(api.expert).toBeDefined();
  });
});

describe('the Expert view reads the library through two commands (T-09U)', () => {
  it('previews the raw arguments being typed: the tokens go to profile_preview beside the edits', async () => {
    const api = await tauri();
    invoke.mockResolvedValue({ model: 'alpha', engine: 'llama-cpp', verdict: { state: 'unknown' }, untyped_args: ['--jinja'] });

    const preview = await api.expert?.previewArgs('alpha', [{ field: 'kv.k', value: 'q8_0' }], ['-ngl', '99', '--jinja']);

    expect(invoke).toHaveBeenCalledWith('profile_preview', {
      modelKey: 'alpha',
      edits: [{ field: 'kv.k', value: 'q8_0' }],
      args: ['-ngl', '99', '--jinja'],
    });
    expect(preview?.untyped_args).toEqual(['--jinja']);
  });

  it('reads the facts of the model: one command, the key, and the document read once at the edge', async () => {
    const api = await tauri();
    invoke.mockResolvedValue({
      model: 'alpha',
      layers: 48,
      options: [
        { field: 'kv.k', value: 'q8_0', lock: null },
        { field: 'kv.k', value: 'turbo3', lock: { code: 'needs_build', build: 'turbo' } },
        { field: 'speculative.mode', value: 'ngram', lock: { code: 'a_code_from_a_newer_shell' } },
      ],
      draft_model: { code: 'unknown' },
      mtp_head: true,
      sampling_sets: [{ id: 'qwen-coding', label: 'qwen-coding', values: [{ name: 'temperature', value: '0.7' }] }],
      projector: { file: 'mmproj.gguf', size_mib: 922 },
    });

    const facts = await api.expert?.facts('alpha');

    expect(invoke).toHaveBeenCalledWith('profile_facts', { modelKey: 'alpha' });
    expect(facts).toMatchObject({ layers: 48, mtpHead: true, draftModel: { code: 'unknown' } });
    expect(facts?.kvTypes).toEqual([
      { value: 'q8_0', lock: null },
      { value: 'turbo3', lock: { code: 'needs_build', build: 'turbo' } },
    ]);
    // A lock the window does not know is "cannot tell", never "available".
    expect(facts?.options.find((option) => option.value === 'ngram')?.lock).toEqual({ code: 'unknown' });
    expect(facts?.projector).toEqual({ file: 'mmproj.gguf', sizeMib: 922 });
    expect(facts?.samplingSets[0]?.values).toEqual([{ name: 'temperature', value: '0.7' }]);
  });
});
