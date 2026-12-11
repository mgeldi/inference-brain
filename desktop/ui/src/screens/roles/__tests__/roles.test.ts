import { describe, expect, it } from 'vitest';

import { createFixtureApi, FIXTURE_TOKEN } from '../../../api/fixtureApi';
import { loadScenario } from '../../../api/fixtureData';
import { parseFixtureOptions, SCENARIO_NAMES, type ScenarioName } from '../../../api/fixtureOptions';
import { RoleAssignedSchema, RoleClearedSchema, clearRoleAction, setRoleAction } from '../../../api/roles';
import { RoleUsageSchema } from '../../../api/roleUsage';
import type { Dashboard, JobSnapshot } from '../../../api/types';
import { liveStateOf } from '../../../app/liveState';
import { NBSP, createI18n } from '../../../i18n';
import { buildItems } from '../../models/items';
import {
  EMPTY_DRAFT,
  conflictsOf,
  costOf,
  exampleParts,
  exampleRequest,
  modesOf,
  problemsOf,
  rolesOf,
  viewOf,
  withModel,
  type Context,
  type Cost,
  type Draft,
} from '../model';
import { clearAction, saveAction } from '../useRoleActions';
import { costWords, lastSwitchLine, modelLine } from '../words';

async function scene(name: ScenarioName): Promise<{ readonly dashboard: Dashboard; readonly context: Context }> {
  const scenario = await loadScenario(name);
  const dashboard = scenario.dashboard;
  if (dashboard === null) throw new Error(`${name} has no dashboard`);
  return { dashboard, context: contextOf(dashboard, scenario.product) };
}

function contextOf(dashboard: Dashboard, product: Awaited<ReturnType<typeof loadScenario>>['product']): Context {
  const live = liveStateOf({ connection: 'connected', dashboard, product });
  const items = new Map(buildItems({ dashboard, product, live }).map((item) => [item.key, item]));
  return { dashboard, items, live, routing: 'route', listening: true };
}

function costs(context: Context): Record<string, Cost['kind']> {
  return Object.fromEntries(rolesOf(context.dashboard).map((role) => [role.name, costOf(role, context).kind]));
}

describe('cost_column_comes_from_the_routing_view_not_a_constant', () => {
  it('reads five different costs out of one running daemon', async () => {
    const { context } = await scene('ready');

    expect(costs(context)).toEqual({
      approval: 'ownPort',
      coder: 'unusable',
      orchestrator: 'immediate',
      swarm: 'switch',
      worker: 'restart',
    });
    const worker = rolesOf(context.dashboard).find((role) => role.name === 'worker');
    if (worker === undefined) throw new Error('no worker');
    // The seconds are the running launch's own time to ready, not a number of the table.
    expect(costOf(worker, context)).toEqual({ kind: 'restart', seconds: 8 });
    expect(costOf({ ...worker, name: 'again' }, { ...context, dashboard: { ...context.dashboard, status: { ...context.dashboard.status, startup: null } } })).toEqual({
      kind: 'restart',
      seconds: null,
    });
  });

  it('moves with the mode that runs: the roles swap places when the daemon runs the other mode', async () => {
    const { dashboard, context } = await scene('ready');
    const primary = dashboard.runtime?.primary;
    if (primary === undefined) throw new Error('no runtime');
    const moved: Dashboard = { ...dashboard, runtime: { ...dashboard.runtime, primary: { ...primary, mode: 'instruct' } } } as Dashboard;

    const costsNow = costs({ ...context, dashboard: moved });

    expect(costsNow.worker).toBe('immediate');
    expect(costsNow.orchestrator).toBe('restart');
  });

  it('distinguishes a stopped service, a parked model, a requested mode, and a pending load', async () => {
    expect(costs((await scene('stopped-by-user')).context).orchestrator).toBe('unusable');
    expect(costs((await scene('failed')).context).orchestrator).toBe('unusable');
    const sleeping = (await scene('sleeping')).context;
    const orchestrator = rolesOf(sleeping.dashboard).find((role) => role.name === 'orchestrator');
    if (orchestrator === undefined) throw new Error('no orchestrator');
    expect(costOf(orchestrator, sleeping)).toEqual({ kind: 'start' });
    expect(costOf({ ...orchestrator, mode: null }, sleeping)).toEqual({ kind: 'wake' });
    expect(costs(sleeping).swarm).toBe('switch');
    expect(costs((await scene('loading')).context).orchestrator).toBe('waiting');
    expect(costs((await scene('lease')).context).orchestrator).toBe('unusable');
  });

  it('shows a pause only for requests that need a load or switch', async () => {
    for (const sceneName of ['ready', 'sleeping'] as const) {
      const { dashboard, context } = await scene(sceneName);
      const paused = { ...context, dashboard: { ...dashboard, status: { ...dashboard.status, model_loading_paused: true } } };
      const ask = (name: string): Cost => {
        const role = rolesOf(dashboard).find((entry) => entry.name === name);
        if (role === undefined) throw new Error(`no ${name}`);
        return costOf(role, paused);
      };
      expect(ask('swarm')).toEqual({ kind: 'unusable', why: 'paused' });
      expect(ask('orchestrator')).toEqual(sceneName === 'ready' ? { kind: 'immediate' } : { kind: 'unusable', why: 'paused' });
    }
  });

  it('uses the answering model in loaded routing and rejects mismatches in fixed routing', async () => {
    const { dashboard, context } = await scene('ready');
    const model = context.live.model;
    if (model === null) throw new Error('no current model');
    const roles = Object.fromEntries(rolesOf(dashboard).map((role) => [role.name, role]));
    const loaded = { ...context, routing: 'loaded' as const };
    const fixed = { ...context, routing: 'fixed' as const };
    for (const name of ['swarm', 'worker'] as const) {
      const role = roles[name];
      if (role === undefined) throw new Error(`no ${name}`);
      expect(costOf(role, loaded)).toEqual({ kind: 'current', model: model.name, state: 'ready' });
      expect(costOf(role, fixed)).toEqual({ kind: 'unusable', why: 'fixed' });
    }
    const swarm = roles.swarm;
    if (swarm === undefined) throw new Error('no swarm');
    expect(viewOf(swarm, loaded).state).toEqual({ kind: 'idle' });
    expect(costOf({ ...swarm, model: 'nobody' }, loaded)).toEqual({ kind: 'current', model: model.name, state: 'ready' });
  });

  it('is unusable for the reasons the daemon would refuse for', async () => {
    const { dashboard, context } = await scene('ready');
    const ask = (model: string, mode: string | null): Cost => costOf({ name: 'probe', model, mode }, context);

    expect(ask('gale-code-24b', 'thinking')).toEqual({ kind: 'unusable', why: 'downloading' });
    expect(ask('nobody', null)).toEqual({ kind: 'unusable', why: 'unknown' });
    // A model with no runtime modes cannot be asked for one (409 `mode_not_applied`).
    expect(ask('borealis-27b', 'thinking')).toEqual({ kind: 'unusable', why: 'mode', mode: 'thinking' });
    expect(ask('cinder-27b-awq', null)).toEqual({ kind: 'unusable', why: 'engine' });
    expect(dashboard.models.models.find((row) => row.key === 'gale-code-24b')?.availability).toBe('missing');
  });

  it('says every cost in both languages, and the line under the model', async () => {
    const { context } = await scene('ready');
    for (const language of ['en', 'de'] as const) {
      const i18n = createI18n(language);
      for (const role of rolesOf(context.dashboard)) {
        const view = viewOf(role, context);
        expect(costWords(view.cost, i18n).text).not.toMatch(/^roles\./);
        expect(modelLine(view, i18n)).not.toMatch(/roles\./);
      }
    }
    const worker = viewOf({ name: 'worker', model: 'strata-swift-1-5-iq3-s', mode: 'instruct' }, context);
    expect(costWords(worker.cost, createI18n('en')).text).toBe(`Restart ~8${NBSP}s, another mode`);
    expect(modelLine(worker, createI18n('de'))).toBe('Ohne Denken · anderer Modus');
  });

  it('never throws over any scenario that has a dashboard', async () => {
    for (const name of SCENARIO_NAMES) {
      const scenario = await loadScenario(name);
      if (scenario.dashboard === null) continue;
      const { dashboard } = scenario;
      const context = contextOf(dashboard, scenario.product);
      expect(() => rolesOf(dashboard).map((role) => viewOf(role, context))).not.toThrow();
    }
  });
});

describe('two_modes_one_model_warns', () => {
  const roles = [
    { name: 'orchestrator', model: 'aster', mode: 'deep' },
    { name: 'worker', model: 'aster', mode: 'instruct' },
    { name: 'swarm', model: 'borealis', mode: null },
    { name: 'twin', model: 'aster', mode: 'deep' },
  ];

  it('names the roles that share the model and not the mode', () => {
    const worker: Draft = { name: 'worker', model: 'aster', mode: 'instruct' };

    expect(conflictsOf(roles, worker).map((role) => role.name)).toEqual(['orchestrator', 'twin']);
  });

  it('is quiet when the mode is the same, the model another, or there is no model yet', () => {
    expect(conflictsOf(roles, { name: 'worker', model: 'aster', mode: 'deep' })).toEqual([]);
    expect(conflictsOf(roles, { name: 'worker', model: 'borealis', mode: 'deep' }).map((role) => role.name)).toEqual(['swarm']);
    expect(conflictsOf(roles, { name: 'new', model: '', mode: null })).toEqual([]);
  });

  it('counts a role that asks no mode against one that asks one', () => {
    expect(conflictsOf(roles, { name: 'plain', model: 'aster', mode: null }).map((role) => role.name)).toEqual(['orchestrator', 'worker', 'twin']);
  });

  it('drops the mode a model does not have, and keeps the one it has', async () => {
    const { dashboard } = await scene('ready');
    const rows = dashboard.models.models;
    const draft: Draft = { name: 'x', model: 'aster-35b-a3b', mode: 'deep' };

    expect(withModel(draft, 'gale-code-24b', rows).mode).toBe('deep');
    expect(withModel(draft, 'borealis-27b', rows).mode).toBeNull();
    expect(modesOf(rows.find((row) => row.key === 'borealis-27b'), null)).toEqual([]);
    expect(modesOf(rows.find((row) => row.key === 'aster-35b-a3b'), 'odd')).toContain('odd');
  });
});

describe('set_and_clear_dispatch_the_role_actions', () => {
  it('builds the two actions the product service has, with the mode stated even when there is none', () => {
    expect(saveAction({ name: 'coder', model: 'gale-code-24b', mode: 'thinking' })).toEqual({
      action: 'set_role',
      name: 'coder',
      model: 'gale-code-24b',
      mode: 'thinking',
    });
    expect(saveAction({ name: 'chat', model: 'aster-35b-a3b', mode: null })).toEqual(setRoleAction('chat', 'aster-35b-a3b', null));
    expect(clearAction('chat')).toEqual(clearRoleAction('chat'));
    expect(clearAction('chat')).toEqual({ action: 'clear_role', name: 'chat' });
  });

  it('plays through the fixture: a set role appears in the dashboard, a cleared one is gone, and both answer in the wire shapes', async () => {
    const api = await createFixtureApi(parseFixtureOptions('?scenario=ready'));
    const jobs: JobSnapshot[] = [];
    api.subscribe((event) => {
      if (event.kind === 'product') jobs.splice(0, jobs.length, ...event.snapshot.jobs);
    });

    const set = await api.dispatch(saveAction({ name: 'planner', model: 'strata-swift-1-5-iq3-s', mode: 'thinking' }));
    const roles = (await api.dashboard()).models.roles;
    expect(roles.planner).toEqual({ model: 'strata-swift-1-5-iq3-s', mode: 'thinking' });
    const assigned = RoleAssignedSchema.parse(jobs.find((job) => job.id === set)?.result);
    expect(assigned.mode_conflict).toBe(true);
    expect(assigned.other_roles.map((role) => role.name)).toEqual(['orchestrator', 'worker']);

    const cleared = await api.dispatch(clearAction('planner'));
    expect((await api.dashboard()).models.roles.planner).toBeUndefined();
    expect(RoleClearedSchema.parse(jobs.find((job) => job.id === cleared)?.result).role).toBe('planner');
    expect(api.fixture.calls).toEqual(expect.arrayContaining(['dispatch set_role', 'dispatch clear_role']));
    api.fixture.dispose();
  });

  it('refuses in the words of the loader and leaves the table as it was', async () => {
    const api = await createFixtureApi(parseFixtureOptions('?scenario=ready'));
    const jobs: JobSnapshot[] = [];
    api.subscribe((event) => {
      if (event.kind === 'product') jobs.splice(0, jobs.length, ...event.snapshot.jobs);
    });
    const before = Object.keys((await api.dashboard()).models.roles);

    const job = await api.dispatch(saveAction({ name: 'ghost', model: 'no-such-model', mode: null }));

    expect(jobs.find((candidate) => candidate.id === job)?.status).toBe('failed');
    expect(jobs.find((candidate) => candidate.id === job)?.error).toContain('no-such-model');
    expect(Object.keys((await api.dashboard()).models.roles)).toEqual(before);
    api.fixture.dispose();
  });
});

describe('example_request_is_copyable_and_contains_the_current_address_without_the_key', () => {
  const address = 'http://127.0.0.1:8081/v1';

  it('has the method, the address, the role as the model, and a place for the key', () => {
    const text = exampleRequest({ role: 'worker', address, keyNeeded: true });

    expect(text.split('\n')[0]).toBe('POST http://127.0.0.1:8081/v1/chat/completions');
    expect(text).toContain('"model": "worker"');
    expect(text).toContain('Authorization: Bearer <key>');
  });

  it('is valid JSON after its head', () => {
    const text = exampleRequest({ role: 'worker', address, keyNeeded: true });
    const body = text.slice(text.indexOf('{'));

    expect(JSON.parse(body)).toEqual({ model: 'worker', messages: [{ role: 'user', content: 'Hi' }] });
  });

  it('carries no key and no Authorization line when the port asks for none', () => {
    const open = exampleRequest({ role: 'worker', address, keyNeeded: false });

    expect(open).not.toContain('Authorization');
    expect(open).not.toContain('Bearer');
    expect(exampleRequest({ role: 'worker', address, keyNeeded: true })).not.toContain(FIXTURE_TOKEN);
  });

  it('follows the address it is given, and says the path alone without one', () => {
    expect(exampleRequest({ role: 'coder', address: 'http://[::1]:9000/v1', keyNeeded: false })).toContain('POST http://[::1]:9000/v1/chat/completions');
    expect(exampleRequest({ role: 'coder', address: null, keyNeeded: false }).split('\n')[0]).toBe('POST /v1/chat/completions');
  });

  it('quotes a role name the way JSON does, and splits around it for the display', () => {
    const parts = exampleParts({ role: 'we"ird', address, keyNeeded: false });

    expect(parts.role).toBe('"we\\"ird"');
    expect(`${parts.head}${parts.role}${parts.tail}`).toBe(exampleRequest({ role: 'we"ird', address, keyNeeded: false }));
  });
});

describe('unknown_model_is_an_inline_error', () => {
  async function inputs() {
    const { dashboard } = await scene('ready');
    return { isNew: false, existing: rolesOf(dashboard), rows: dashboard.models.models };
  }

  it('names a model the catalog does not have, and one that is not chosen yet', async () => {
    const input = await inputs();

    expect(problemsOf({ name: 'ghost', model: 'no-such-model', mode: null }, input).model).toBe('unknown');
    expect(problemsOf({ name: 'ghost', model: '', mode: null }, input).model).toBe('none');
    expect(problemsOf({ name: 'worker', model: 'aster-35b-a3b', mode: 'instruct' }, input)).toEqual({ name: null, model: null });
  });

  it('checks a new name the way the catalog does: characters, length, a name in use, a name a model has', async () => {
    const input = { ...(await inputs()), isNew: true };
    const name = (text: string) => problemsOf({ ...EMPTY_DRAFT, name: text, model: 'aster-35b-a3b' }, input).name;

    expect(name('')).toBe('empty');
    expect(name('has space')).toBe('chars');
    expect(name('..')).toBe('chars');
    expect(name('a'.repeat(97))).toBe('long');
    expect(name('worker')).toBe('taken');
    expect(name('aster-35b-a3b')).toBe('clash');
    expect(name('planner')).toBeNull();
    expect(name('a.b_c-d')).toBeNull();
  });

  it('lets an existing role keep its own name', async () => {
    const input = await inputs();

    expect(problemsOf({ name: 'worker', model: 'aster-35b-a3b', mode: null }, input).name).toBeNull();
  });
});

describe('the day the port counts', () => {
  it('reads the usage document tolerantly: missing keys are zero, an unknown key is ignored', () => {
    expect(RoleUsageSchema.parse({})).toEqual({
      requests: {},
      requests_total: {},
      switches: { today: 0, since_start: 0, last: null, refused: 0, refused_since_start: 0 },
    });
    expect(
      RoleUsageSchema.parse({
        requests: { coder: 3 },
        switches: { today: 2, last: { at_ms: 5, from: 'a', from_mode: 'fast', to: 'b', to_mode: null, role: 'coder' }, refused: null },
        extra: true,
      }),
    ).toEqual({
      requests: { coder: 3 },
      requests_total: {},
      switches: {
        today: 2,
        since_start: 0,
        last: { at_ms: 5, from: 'a', from_mode: 'fast', to: 'b', to_mode: null, role: 'coder' },
        refused: 0,
        refused_since_start: 0,
      },
    });
  });

  it('reads a switch of an older document with no mode and no role, as the empty words and null', () => {
    expect(RoleUsageSchema.parse({ switches: { last: { at_ms: 9, from: 'worker', to: 'orchestrator' } } }).switches.last).toEqual({
      at_ms: 9,
      from: 'worker',
      from_mode: null,
      to: 'orchestrator',
      to_mode: null,
      role: '',
    });
  });

  it('words the last switch with the models it moved between, and without an arrow when it moved from nothing', () => {
    const at = Date.UTC(2026, 9, 31, 14, 31);
    const moved = { at_ms: at, from: 'aster-7b', from_mode: null, to: 'borealis-35b', to_mode: null, role: 'orchestrator' };
    expect(lastSwitchLine(moved, createI18n('en'))).toBe(`${createI18n('en').format.clock(at)} · aster-7b → borealis-35b`);
    const cold = lastSwitchLine({ ...moved, from: '' }, createI18n('en'));
    expect(cold).toBe(`${createI18n('en').format.clock(at)} · borealis-35b started`);
    expect(cold).not.toContain('→');
    expect(lastSwitchLine({ ...moved, from: '' }, createI18n('de'))).toContain('borealis-35b gestartet');
    // The daemon sends `null` for a cold start: the schema reads it as the empty text the line tests.
    const parsed = RoleUsageSchema.parse({ switches: { last: { at_ms: at, from: null, to: 'borealis-35b' } } }).switches.last;
    expect(parsed?.from).toBe('');
  });

  it('is answered by the fixture for the roles it has', async () => {
    const api = await createFixtureApi(parseFixtureOptions('?scenario=ready'));

    const usage = await api.roleUsage?.today();

    expect(Object.keys(usage?.requests ?? {}).sort()).toEqual(['approval', 'coder', 'orchestrator', 'swarm', 'worker']);
    expect(usage?.switches.today).toBe(7);
    // The pair a switch moved between is two catalog keys, as the daemon states it, and not role names.
    expect([usage?.switches.last?.from, usage?.switches.last?.to]).toEqual(['borealis-27b', 'aster-35b-a3b']);
    expect(usage?.switches.last?.role).toBe('orchestrator');
    api.fixture.dispose();
  });
});
