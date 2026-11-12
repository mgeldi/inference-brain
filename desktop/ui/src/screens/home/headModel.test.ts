import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../api/fixtureData';
import { SCENARIO_NAMES, type ScenarioName } from '../../api/fixtureOptions';
import { liveStateOf } from '../../app/liveState';
import { createI18n } from '../../i18n';
import { headLine, headOf, startTarget, type HeadAction } from './headModel';

async function head(name: ScenarioName, language: 'en' | 'de' = 'en', daemonStopped = false) {
  const scenario = await loadScenario(name);
  const live = liveStateOf({ connection: scenario.connection, dashboard: scenario.dashboard, product: scenario.product });
  const nowMs = scenario.dashboard?.sampled_at_ms ?? 0;
  return {
    live,
    model: headOf({ live, dashboard: scenario.dashboard, product: scenario.product, daemonStopped, nowMs }, createI18n(language)),
    dashboard: scenario.dashboard,
  };
}

describe('head_has_at_most_three_facts', () => {
  it.each(SCENARIO_NAMES)('%s says its state and at most three facts in both languages', async (name) => {
    for (const language of ['en', 'de'] as const) {
      const { model } = await head(name, language);

      expect(model.title, name).not.toBe('');
      expect(model.label, name).not.toBe('');
      expect(model.facts.length, `${name} ${language}`).toBeLessThanOrEqual(3);
    }
  });
});

describe('the head of each state', () => {
  const offered: readonly (readonly [ScenarioName, readonly HeadAction[], HeadAction | null])[] = [
    ['ready', ['switch'], null],
    ['notel', ['switch'], null],
    ['loading', ['cancel'], null],
    ['restoring', [], null],
    ['sleeping', ['wake', 'switch'], 'wake'],
    ['lease', ['takeBack'], null],
    ['failed', ['retry', 'logs'], 'retry'],
    ['stopped-by-user', ['start', 'switch'], 'start'],
    ['empty', [], null],
    ['daemon-gone', ['startAgain'], 'startAgain'],
  ];

  it.each(offered)('%s offers %j with %s as the primary action', async (name, actions, primary) => {
    const { model } = await head(name);

    expect(model.actions).toEqual(actions);
    expect(model.primary).toBe(primary);
  });

  it('never offers to put the model to sleep by hand (T-097)', async () => {
    for (const name of SCENARIO_NAMES) {
      const { model } = await head(name);
      const entries: readonly string[] = [...model.actions, ...model.more];

      expect(entries, name).not.toContain('sleep');
    }
  });

  it('reads like the mockup: name, state, where it runs, which engine, for how long', async () => {
    const { model } = await head('ready');

    expect(model.title).toBe('Swift 1.5 IQ3_S');
    expect(headLine(model)).toBe('Ready · on the GPU · Strata · up for 59\u00A0min'); // an hour since the start, 8 s of it loading
    expect((await head('ready', 'de')).model.facts[0]).toBe('auf der GPU');
  });

  it('says "on the GPU" on Windows, where the board names the model and no memory of it', async () => {
    // The daemon bounds that holding by the card's use (`fit_machine.gpu_budget_mib` above what is free).
    const { model } = await head('windows');

    expect(model.facts[0]).toBe('on the GPU');
  });

  it('names who has the GPU and since when', async () => {
    const { model } = await head('lease');

    // The lease began with a model loaded, which comes back after it (`status.lease.restores`): the
    // model keeps the head, the state says to whom the card is lent and since when.
    expect(model.label).toBe('GPU lent');
    expect(model.facts[0]).toBe('to render-job');
    expect(model.facts[1]).toMatch(/^for \d+\u00A0min$/);

    // A borrower holds the card and none of the daemon's models comes back: the lease is the head
    // (LB1; more in `borrower.test.ts`).
    const borrower = (await head('borrower')).model;
    expect(borrower.title).toBe('GPU lent to voice-agent');
    expect(borrower.label).toBe('GPU lent');
  });

  it('says what was found before anything is set up', async () => {
    const { model } = await head('empty');

    expect(model.title).toBe('No model yet');
    expect(model.label).toBe('Not set up yet');
    expect(model.facts).toEqual(['NVIDIA GeForce RTX 5090 · 32\u00A0GB found']);
  });

  it('says it was stopped when the owner stopped the daemon, and not-answering otherwise', async () => {
    expect((await head('daemon-gone')).model.label).toBe('Not answering');
    expect((await head('daemon-gone', 'en', true)).model.label).toBe('Stopped');
    expect((await head('daemon-gone')).model.title).toBe('Background service');
  });

  it('offers to start the model the state is about, else the catalog default', async () => {
    const stopped = await head('stopped-by-user');
    const fresh = await head('failed');

    expect(startTarget(stopped.live, stopped.dashboard)).toBe('aster-35b-a3b');
    expect(startTarget(fresh.live, fresh.dashboard)).toBe('aster-35b-a3b');
  });
});
