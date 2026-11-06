import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { IbError } from '../api';
import { createFixtureApi, type FixtureApi } from '../fixtureApi';
import { SWITCH_MS, parseFixtureOptions } from '../fixtureOptions';
import type { IbEvent } from '../types';

// What the fixture API does for the start page: a sample answers after a moment with its text as the
// job's result, a daemon that is gone comes back when it is started, a lease ends when it is revoked,
// and a spec can script the daemon's refusal of the next mutation.

let api: FixtureApi | null = null;

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  api?.fixture.dispose();
  api = null;
  vi.useRealTimers();
});

async function open(query: string): Promise<FixtureApi> {
  api = await createFixtureApi(parseFixtureOptions(query));
  return api;
}

describe('a sample request', () => {
  it('runs, then answers with the text as the job result', async () => {
    const fixture = await open('?scenario=ready&lang=de');
    const id = await fixture.dispatch({ action: 'sample_inference', model: 'aster-35b-a3b', prompt: 'Hi' });

    expect((await fixture.productSnapshot()).jobs.find((job) => job.id === id)?.status).toBe('running');
    await vi.advanceTimersByTimeAsync(400);
    const job = (await fixture.productSnapshot()).jobs.find((candidate) => candidate.id === id);
    expect(job?.status).toBe('succeeded');
    expect(job?.result).toEqual({ model: 'aster-35b-a3b', response: 'Die lokale Verbindung steht und antwortet.' });
  });

  it('takes longer on an engine that reports no speed', async () => {
    const fixture = await open('?scenario=notel');
    const id = await fixture.dispatch({ action: 'sample_inference', model: 'cinder-27b-awq', prompt: 'Hi' });

    await vi.advanceTimersByTimeAsync(400);
    expect((await fixture.productSnapshot()).jobs.find((job) => job.id === id)?.status).toBe('running');
    await vi.advanceTimersByTimeAsync(200);
    expect((await fixture.productSnapshot()).jobs.find((job) => job.id === id)?.status).toBe('succeeded');
  });
});

describe('a scripted refusal', () => {
  it('rejects the next command with its words, once', async () => {
    const fixture = await open('?scenario=stopped-by-user');
    fixture.fixture.refuseNext({ words: 'a switch is already running (409)', how: 'rejection' });

    await expect(
      fixture.dispatch({ action: 'control', command: { action: 'start_model', model: 'aster-35b-a3b', preset: 'balanced', port: null } }),
    ).rejects.toMatchObject({ kind: 'refused', message: 'a switch is already running (409)' });
    await expect(
      fixture.dispatch({ action: 'control', command: { action: 'start_model', model: 'aster-35b-a3b', preset: 'balanced', port: null } }),
    ).resolves.toMatch(/^fixture-job-/);
  });

  it('fails the job of an accepted command with its words', async () => {
    const fixture = await open('?scenario=stopped-by-user');
    fixture.fixture.refuseNext({ words: 'the GPU is lent (503)', how: 'job' });

    const id = await fixture.dispatch({ action: 'control', command: { action: 'start_model', model: 'aster-35b-a3b', preset: 'balanced', port: null } });
    const job = (await fixture.productSnapshot()).jobs.find((candidate) => candidate.id === id);

    expect(job).toMatchObject({ status: 'failed', error: 'the GPU is lent (503)' });
    expect((await fixture.dashboard()).status.state).toBe('stopped');
  });

  it('refuses a daemon start and a lease take-back in words as well', async () => {
    const gone = await open('?scenario=daemon-gone');
    gone.fixture.refuseNext({ words: 'attach only', how: 'rejection' });
    await expect(gone.daemon.start()).rejects.toBeInstanceOf(IbError);
    gone.fixture.dispose();

    const lent = await open('?scenario=lease');
    lent.fixture.refuseNext({ words: 'busy (503)', how: 'rejection' });
    await expect(lent.lease.revoke()).rejects.toMatchObject({ message: 'busy (503)' });
    expect((await lent.dashboard()).status.lease.holders).toHaveLength(1);
  });
});

describe('the daemon and the lease', () => {
  it('a daemon that is gone answers again, with no model, a moment after it is started', async () => {
    const fixture = await open('?scenario=daemon-gone');
    const events: IbEvent[] = [];
    fixture.subscribe((event) => events.push(event));
    await vi.advanceTimersByTimeAsync(0);

    const started = fixture.daemon.start();
    await vi.advanceTimersByTimeAsync(800);
    await started;

    expect(events.some((event) => event.kind === 'connection' && event.state === 'connected')).toBe(true);
    expect((await fixture.dashboard()).status.state).toBe('stopped');
    expect(fixture.fixture.calls).toContain('daemon.start');
  });

  it('a lease ends when it is revoked, and the model loads again', async () => {
    const fixture = await open('?scenario=lease');

    const revoked = fixture.lease.revoke();
    await vi.advanceTimersByTimeAsync(0);
    await revoked;
    expect((await fixture.dashboard()).status.lease.holders).toEqual([]);
    expect((await fixture.dashboard()).status.state).toBe('running');
    await vi.advanceTimersByTimeAsync(SWITCH_MS + 100);
    expect((await fixture.dashboard()).status.startup?.state).toBe('ready');
  });
});
