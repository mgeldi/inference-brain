import { beforeEach, describe, expect, it, vi } from 'vitest';

import type { IbEvent } from '../types';

// A window that is built after the last one went away has heard none of the connection changes it
// missed (the poller tells a change only). The shell answers `app_ready` with where the connection
// stands, and the Tauri API tells the page that answer as the `connection` event it would have been:
// an answer cannot be lost to a listener that is not attached yet, as an event can.

let reply: unknown = null;
// The reply of the command, when the test holds it back: it is answered when the test says so.
let held: ((value: unknown) => void) | null = null;
// The listeners the page attached, by channel: the test plays the shell's events through them.
const attached = new Map<string, (message: { payload: unknown }) => void>();
vi.mock('@tauri-apps/api/event', () => ({
  listen: (name: string, handler: (message: { payload: unknown }) => void) => {
    attached.set(name, handler);
    return Promise.resolve(() => undefined);
  },
}));
vi.mock('@tauri-apps/api/core', () => ({
  invoke: () =>
    held === null
      ? Promise.resolve(reply)
      : new Promise((resolve) => {
          held = resolve;
        }),
}));

beforeEach(() => {
  reply = null;
  held = null;
  attached.clear();
});

async function api() {
  const { createTauriApi } = await import('../tauriApi');
  return createTauriApi();
}

describe('the answer of app_ready', () => {
  it('reaches a page that listens as the connection event', async () => {
    const shell = await api();
    const heard: IbEvent[] = [];
    const stop = shell.subscribe((event) => heard.push(event));

    reply = 'lost';
    await shell.shell.appReady();
    reply = 'gone';
    await shell.shell.appReady();
    stop();

    expect(heard).toEqual([
      { kind: 'connection', state: 'lost' },
      { kind: 'connection', state: 'gone' },
    ]);
  });

  it('says nothing when the shell has no state yet', async () => {
    const shell = await api();
    const heard: IbEvent[] = [];
    shell.subscribe((event) => heard.push(event));

    reply = null;
    await shell.shell.appReady();

    expect(heard).toEqual([]);
  });

  it('waits for a page that has not started listening, and tells it once', async () => {
    const shell = await api();
    reply = 'gone';
    await shell.shell.appReady();

    const first: IbEvent[] = [];
    shell.subscribe((event) => first.push(event));
    const second: IbEvent[] = [];
    shell.subscribe((event) => second.push(event));

    expect(first).toEqual([{ kind: 'connection', state: 'gone' }]);
    expect(second, 'an answer is told once').toEqual([]);
  });

  it('is dropped when a connection event arrived while the question was out', async () => {
    const shell = await api();
    const heard: IbEvent[] = [];
    shell.subscribe((event) => heard.push(event));

    // the question goes out; the poller's transition overtakes the reply on the way back
    held = () => undefined;
    const asked = shell.shell.appReady();
    attached.get('ib://connection')?.({ payload: 'connected' });
    held('lost');
    await asked;

    expect(heard, 'the older answer must not overwrite the newer event').toEqual([
      { kind: 'connection', state: 'connected' },
    ]);
  });

  it('still reaches a page whose only events came before the question', async () => {
    const shell = await api();
    const heard: IbEvent[] = [];
    shell.subscribe((event) => heard.push(event));
    attached.get('ib://connection')?.({ payload: 'connected' });

    reply = 'lost';
    await shell.shell.appReady();

    expect(heard).toEqual([
      { kind: 'connection', state: 'connected' },
      { kind: 'connection', state: 'lost' },
    ]);
  });

  it('refuses an answer that is not a connection state, naming no value', async () => {
    const shell = await api();
    reply = 'sleepy';

    await expect(shell.shell.appReady()).rejects.toThrow(/not readable/);
  });
});
