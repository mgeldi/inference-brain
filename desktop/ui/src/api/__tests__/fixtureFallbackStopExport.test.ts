import { afterEach, describe, expect, it, vi } from 'vitest';

import { createFixtureApi, type FixtureApi } from '../fixtureApi';
import { SWITCH_MS, parseFixtureOptions } from '../fixtureOptions';
import { NO_FALLBACK_WORDS, fallbackKey } from '../fixtureService';
import { loadScenario } from '../fixtureData';

// The three actions the fixture build answers for the start page and Settings: the switch to the fallback
// model, the stop of the service (which leaves the daemon-gone state), and the export of the model list.

let api: FixtureApi | null = null;

afterEach(() => {
  api?.fixture.dispose();
  api = null;
});

async function open(query: string): Promise<FixtureApi> {
  api = await createFixtureApi(parseFixtureOptions(query));
  return api;
}

async function job(fixture: FixtureApi, id: string) {
  return (await fixture.productSnapshot()).jobs.find((candidate) => candidate.id === id);
}

describe('the fallback model', () => {
  it('is the status\'s fallback_model of the default scenario', async () => {
    const { dashboard } = await loadScenario('ready');
    if (dashboard === null) throw new Error('the ready scenario has a dashboard');

    expect(fallbackKey(dashboard)).toBe('gale-code-24b');
    expect(fallbackKey({ ...dashboard, status: { ...dashboard.status, fallback_model: '' } })).toBeNull();
  });

  it('is switched to: the model of the start is the fallback, the job runs until the switch is over, then ends well', async () => {
    vi.useFakeTimers();
    try {
      const fixture = await open('?scenario=ready');
      const id = await fixture.dispatch({ action: 'control', command: { action: 'fallback' } });

      expect((await job(fixture, id))?.status).toBe('running');
      expect((await fixture.dashboard()).status.model).toBe('gale-code-24b');
      vi.advanceTimersByTime(SWITCH_MS + 1);
      expect((await job(fixture, id))?.status).toBe('succeeded');
      expect((await fixture.dashboard()).status.model).toBe('gale-code-24b');
    } finally {
      vi.useRealTimers();
    }
  });

  it('fails the job in the daemon\'s words when the catalog names no fallback', async () => {
    const fixture = await open('?scenario=empty');
    const id = await fixture.dispatch({ action: 'control', command: { action: 'fallback' } });

    const ended = await job(fixture, id);
    expect(ended?.status).toBe('failed');
    expect(ended?.error).toBe(NO_FALLBACK_WORDS);
  });
});

describe('stopping the service', () => {
  it('ends the job well and leaves the daemon-gone state: no connection, no dashboard', async () => {
    const fixture = await open('?scenario=ready');
    const id = await fixture.dispatch({ action: 'control', command: { action: 'shutdown' } });

    expect((await job(fixture, id))?.status).toBe('succeeded');
    expect(fixture.fixture.scenario).toBe('daemon-gone');
    await expect(fixture.dashboard()).rejects.toThrow();
  });

  it('is refused in the words a spec scripted', async () => {
    const fixture = await open('?scenario=ready');
    fixture.fixture.refuseNext({ words: 'this window was opened to attach only', how: 'job' });
    const id = await fixture.dispatch({ action: 'control', command: { action: 'shutdown' } });

    const ended = await job(fixture, id);
    expect(ended?.status).toBe('failed');
    expect(ended?.error).toBe('this window was opened to attach only');
    expect(fixture.fixture.scenario).toBe('ready');
  });
});

describe('exporting the model list', () => {
  it('ends the job well, with the path it wrote', async () => {
    const fixture = await open('?scenario=ready');
    const id = await fixture.dispatch({ action: 'export_catalog', destination: '~/Documents/inference-brain-models-20261103-090507.toml' });

    const ended = await job(fixture, id);
    expect(ended?.status).toBe('succeeded');
    expect(ended?.result).toEqual({ destination: '~/Documents/inference-brain-models-20261103-090507.toml' });
  });

  it('is refused with the service\'s words when there is no path', async () => {
    const fixture = await open('?scenario=ready');
    const id = await fixture.dispatch({ action: 'export_catalog', destination: ' ' });

    expect((await job(fixture, id))?.error).toBe('export path has no parent');
  });
});
