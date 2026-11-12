import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { IbError } from '../api';
import { FIXTURE_TOKEN, createFixtureApi, type FixtureApi } from '../fixtureApi';
import { installFixtureChrome, type PageLike } from '../fixtureChrome';
import { energyOptions } from '../fixtureEnergy';
import { loadScenario, retarget, scenarioFileNames, shiftEpoch } from '../fixtureData';
import {
  FIXTURE_SENTINEL,
  SCENARIO_NAMES,
  SWITCH_MS,
  fixtureQuery,
  parseFixtureOptions,
  type ScenarioName,
} from '../fixtureOptions';
import type { IbEvent } from '../types';

function options(scenario: ScenarioName) {
  return parseFixtureOptions(`?scenario=${scenario}`);
}

describe('the scenario files', () => {
  it('every scenario parses with the schemas', async () => {
    expect(scenarioFileNames()).toEqual([...SCENARIO_NAMES].sort());
    for (const name of SCENARIO_NAMES) {
      const scenario = await loadScenario(name);
      expect(scenario.scenario, name).toBe(name);
    }
  });

  it('a scenario without a daemon is the one that has no dashboard, gateway or history', async () => {
    for (const name of SCENARIO_NAMES) {
      const scenario = await loadScenario(name);
      const gone = scenario.connection === 'gone';
      expect(gone, name).toBe(name === 'daemon-gone');
      expect(scenario.dashboard === null, name).toBe(gone);
      expect(scenario.gateway === null, name).toBe(gone);
      expect(scenario.telemetry_history === null, name).toBe(gone);
    }
  });

  it('the default scenario shows every state a model card needs', async () => {
    const ready = await loadScenario('ready');
    const rows = ready.dashboard?.models.models ?? [];
    expect(rows).toHaveLength(9);
    expect(ready.dashboard?.status.model).toBe('strata-swift-1-5-iq3-s');
    expect(rows.map((row) => row.key)).toContain(ready.dashboard?.status.model);
    const availability = new Set(rows.map((row) => row.availability));
    expect([...availability].sort()).toEqual(['available', 'backend-missing', 'missing']);
    expect(rows.some((row) => row.offloads_weights)).toBe(true);
    const gpuMib = ready.product.hardware.gpu[0]?.memory_mib ?? 0;
    expect(rows.some((row) => (row.vram_estimate_mib ?? 0) > gpuMib && row.engine_family === 'vllm')).toBe(true);
    expect(new Set(rows.map((row) => row.engine_family))).toEqual(
      new Set(['llama-cpp', 'vllm', 'freetoken', 'strata']),
    );
    expect(ready.product.jobs.some((job) => job.stage === 'downloading' && job.status === 'running')).toBe(true);
    expect(ready.dashboard?.status.approval.state).toBe('running');
  });

  it('the other states say what they are', async () => {
    const [loading, restoring, sleeping, lease, failed, notel, empty, many] = await Promise.all(
      ['loading', 'restoring', 'sleeping', 'lease', 'failed', 'notel', 'empty', 'many-models'].map((name) =>
        loadScenario(name as ScenarioName),
      ),
    );
    expect(loading?.dashboard?.status.startup?.progress?.vram_mib).toBeGreaterThan(0);
    expect(restoring?.dashboard?.status.startup?.state).toBe('restoring_cache');
    expect(sleeping?.dashboard?.status.hibernation.state).toBe('sleeping');
    expect(lease?.dashboard?.status.lease.holders.length).toBe(1);
    expect(failed?.dashboard?.status.recovery?.action).toBe('stayed_stopped');
    expect(notel?.dashboard?.status.request_telemetry.gap?.code).toBe('not_read');
    expect(notel?.dashboard?.status.backend).toBe('vLLM');
    expect(empty?.product.catalog.configured).toBe(false);
    expect(empty?.dashboard?.models.models).toEqual([]);
    expect(many?.dashboard?.models.models).toHaveLength(150);
    expect(new Set(many?.dashboard?.models.models.map((row) => row.key)).size).toBe(150);
  });

  it('no scenario carries a token, a user name or a real path', async () => {
    for (const name of SCENARIO_NAMES) {
      const text = JSON.stringify(await loadScenario(name));
      expect(text, name).not.toContain('ib_test_');
      // A Windows home is the privacy gate's placeholder `user` (the `windows` scenario's places).
      expect(text, name).not.toMatch(/\/home\/|\/Users\/|[A-Za-z]:\\\\Users\\\\(?!user\\\\)/);
    }
  });
});

describe('the fixture API', () => {
  let api: FixtureApi;

  beforeEach(() => {
    vi.useFakeTimers({ now: Date.UTC(2032, 5, 1, 8, 0, 0) });
  });

  afterEach(() => {
    api.fixture.dispose();
    vi.useRealTimers();
  });

  it('fixture api switch runs loading then ready', async () => {
    api = await createFixtureApi(options('stopped-by-user'));
    const events: IbEvent[] = [];
    api.subscribe((event) => events.push(event));

    const job = await api.dispatch({
      action: 'control',
      command: { action: 'start_model', model: 'borealis-27b', preset: 'balanced', port: null },
    });

    let dashboard = await api.dashboard();
    expect(dashboard.transition?.phase).toBe('loading');
    expect(dashboard.status.model).toBe('borealis-27b');
    expect((await api.productSnapshot()).jobs.find((entry) => entry.id === job)?.status).toBe('running');

    await vi.advanceTimersByTimeAsync(SWITCH_MS - 1);
    expect((await api.dashboard()).transition?.phase).toBe('loading');

    await vi.advanceTimersByTimeAsync(1);
    dashboard = await api.dashboard();
    expect(dashboard.transition?.phase).toBe('ready');
    expect(dashboard.status.model).toBe('borealis-27b');
    expect(dashboard.status.startup?.state).toBe('ready');
    expect(dashboard.models.models).toHaveLength(9);
    expect((await api.productSnapshot()).jobs.find((entry) => entry.id === job)?.status).toBe('succeeded');
    const phases = events.flatMap((event) => (event.kind === 'dashboard' ? [event.dashboard.transition?.phase] : []));
    expect(phases).toContain('loading');
    expect(phases.at(-1)).toBe('ready');
  });

  it('answers with the present: sampled_at_ms is now and the history ends now', async () => {
    api = await createFixtureApi(options('ready'));
    const dashboard = await api.dashboard();
    expect(dashboard.sampled_at_ms).toBe(Date.now());
    const history = await api.telemetryHistory();
    expect(history.samples.at(-1)?.t_ms).toBe(Date.now());
    await vi.advanceTimersByTimeAsync(60_000);
    expect((await api.dashboard()).sampled_at_ms).toBe(Date.now());
  });

  it('a scenario without a daemon refuses reads and actions in words, but keeps the product', async () => {
    api = await createFixtureApi(options('daemon-gone'));
    await expect(api.dashboard()).rejects.toBeInstanceOf(IbError);
    await expect(api.gateway()).rejects.toMatchObject({ kind: 'gone' });
    await expect(
      api.dispatch({ action: 'control', command: { action: 'restart' } }),
    ).rejects.toMatchObject({ kind: 'gone' });
    const product = await api.productSnapshot();
    expect(product.last_error).not.toBeNull();
  });

  it('tells a subscriber where things stand, and stops when it unsubscribes', async () => {
    api = await createFixtureApi(options('lease'));
    const kinds: string[] = [];
    const stop = api.subscribe((event) => kinds.push(event.kind));
    await vi.advanceTimersByTimeAsync(0);
    expect(kinds).toEqual(['connection', 'dashboard', 'product']);
    stop();
    await api.fixture.setScenario('ready');
    expect(kinds).toHaveLength(3);
    expect(api.fixture.scenario).toBe('ready');
  });

  it('the token comes through reveal alone', async () => {
    api = await createFixtureApi(options('ready'));
    expect((await api.token.reveal()).value).toBe(FIXTURE_TOKEN);
    const everything = JSON.stringify([
      await api.dashboard(),
      await api.gateway(),
      await api.productSnapshot(),
      await api.prefs.get(),
    ]);
    expect(everything).not.toContain(FIXTURE_TOKEN);
    expect(api.fixture.calls).toEqual(['token.reveal']);
  });

  it('keeps preferences in memory and starts from the address options', async () => {
    api = await createFixtureApi(parseFixtureOptions('?scenario=empty&lang=de&mode=expert&view=list&theme=light&size=large'));
    expect(await api.prefs.get()).toEqual({
      language: 'de',
      theme: 'light',
      contrast: 'normal',
      mode: 'expert',
      models_view: 'list',
      // The fixture stands for a new install, whose first order is the recommended one.
      models_sort: 'recommended',
      ui_size: 'large',
      reduced_motion: false,
      wizard_done: false,
      energy_price: null,
      energy_currency: 'EUR',
    });
    await api.prefs.set({ ...(await api.prefs.get()), mode: 'simple' });
    expect((await api.prefs.get()).mode).toBe('simple');
    // The size is a preference as every other is: the window writes it and reads the same word back.
    await api.prefs.set({ ...(await api.prefs.get()), ui_size: 'compact' });
    expect((await api.prefs.get()).ui_size).toBe('compact');
    // An address that names no size leaves the window at the size of today.
    expect(parseFixtureOptions('?scenario=ready').size).toBe('standard');
  });

  it('the windows scenario is a Windows PC unless the address names another platform', async () => {
    expect(parseFixtureOptions('?scenario=windows').platform).toBe('windows');
    expect(parseFixtureOptions('?scenario=ready').platform).toBe('linux');
    const linux = parseFixtureOptions('?scenario=windows&platform=linux');
    expect(parseFixtureOptions(fixtureQuery(linux)).platform).toBe('linux');
    expect(energyOptions('?scenario=windows').energy).toBe('nocpu');
    expect(energyOptions('?scenario=ready').energy).toBe('on');
    // The product as the installed daemon on Windows serves it (`scripts/generate-desktop-scenarios.py`).
    const windows = await loadScenario('windows');
    expect(windows.product.hardware.os).toBe('windows');
    expect(windows.product.paths.socket).toMatch(/^C:\\ProgramData\\IB-[0-9a-f]{24}\\control\.sock$/);
    expect(windows.dashboard?.host?.cpu_source ?? null).toBeNull();
    expect(windows.dashboard?.host?.cpu_power_w ?? null).toBeNull();
  });
});

describe('the fixture build page', () => {
  it('fixture build marks the page as sample data', () => {
    const attributes = new Map<string, string>();
    const page: PageLike = {
      title: 'Inference Brain',
      documentElement: { setAttribute: (name, value) => attributes.set(name, value) },
    };
    installFixtureChrome(page, parseFixtureOptions('?scenario=lease&theme=light&lang=xx&mode=expert&view=list'));

    expect(page.title).toBe('Inference Brain (sample data)');
    expect(Object.fromEntries(attributes)).toEqual({
      'data-fixture-api': FIXTURE_SENTINEL,
      'data-sample-data': 'true',
      'data-scenario': 'lease',
      'data-locale': 'xx',
      'data-mode': 'expert',
      'data-view': 'list',
      lang: 'en',
      'data-theme': 'light',
    });
  });

  it('reads the address options, and an unknown word is the default', () => {
    expect(parseFixtureOptions('')).toEqual({
      scenario: 'ready',
      theme: null,
      lang: 'en',
      mode: 'simple',
      view: 'cards',
      platform: 'linux',
      facts: 'on',
      login: 'entries',
      size: 'standard',
      switcher: false,
    });
    expect(parseFixtureOptions('?scenario=nope&theme=blue&lang=fr&login=tty&size=enormous&switcher=1')).toMatchObject({
      scenario: 'ready',
      theme: null,
      lang: 'en',
      login: 'entries',
      size: 'standard',
      switcher: true,
    });
    const asked = parseFixtureOptions('?scenario=many-models&theme=dark&lang=de&mode=expert&view=list&platform=windows&facts=off&login=niri&size=compact');
    expect(asked.platform).toBe('windows');
    expect(asked.facts).toBe('off');
    expect(asked.login).toBe('niri');
    expect(asked.size).toBe('compact');
    expect(parseFixtureOptions(fixtureQuery(asked))).toEqual(asked);
  });
});

describe('the transformations', () => {
  it('shiftEpoch moves epoch milliseconds and nothing else', () => {
    const moved = shiftEpoch(
      { sampled_at_ms: 1_893_499_200_000, uptime_ms: 3_600_000, n: 1_893_499_200_000, list: [{ t_ms: 1_893_499_200_001 }] },
      1000,
    );
    expect(moved).toEqual({
      sampled_at_ms: 1_893_499_201_000,
      uptime_ms: 3_600_000,
      n: 1_893_499_200_000,
      list: [{ t_ms: 1_893_499_201_001 }],
    });
  });

  it('retarget renames the running model but leaves the catalog rows alone', async () => {
    const ready = await loadScenario('ready');
    if (ready.dashboard === null) throw new Error('ready has a dashboard');
    const moved = retarget(ready.dashboard, 'halo-e4b');
    expect(moved.status.model).toBe('halo-e4b');
    expect(moved.runtime?.primary.model).toBe('halo-e4b');
    expect(moved.models.models.map((row) => row.key)).toEqual(ready.dashboard.models.models.map((row) => row.key));
  });
});
