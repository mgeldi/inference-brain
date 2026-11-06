import { describe, expect, it, vi } from 'vitest';

import type { IbEvent } from '../types';

// The countdown of a quit is the shell's own event (`ib://quit-progress`): the seconds, and whether
// the stop has a model's memory to save. The Tauri API reads it once, at the edge; a payload that
// does not say is a plain stop, and one that is not a payload is told as unreadable.

type Handler = (message: { payload: unknown }) => void;
const heard = new Map<string, Handler>();

vi.mock('@tauri-apps/api/event', () => ({
  listen: (name: string, handler: Handler) => {
    heard.set(name, handler);
    return Promise.resolve(() => undefined);
  },
}));
vi.mock('@tauri-apps/api/core', () => ({ invoke: () => Promise.resolve(null) }));

async function quitEvents(...payloads: unknown[]): Promise<IbEvent[]> {
  const { createTauriApi } = await import('../tauriApi');
  const events: IbEvent[] = [];
  const stop = createTauriApi().subscribe((event) => events.push(event));
  const deliver = heard.get('ib://quit-progress');
  expect(deliver, 'the API listens for the countdown').toBeDefined();
  for (const payload of payloads) deliver?.({ payload });
  stop();
  return events;
}

describe('ib://quit-progress', () => {
  it('carries the seconds and whether the stop saves a memory', async () => {
    const events = await quitEvents({ elapsed_s: 5, saves_state: true }, { elapsed_s: 6, saves_state: false });

    expect(events).toEqual([
      { kind: 'quit-progress', elapsedS: 5, savesState: true },
      { kind: 'quit-progress', elapsedS: 6, savesState: false },
    ]);
  });

  it('reads a payload without the word as a plain stop', async () => {
    expect(await quitEvents({ elapsed_s: 2 })).toEqual([{ kind: 'quit-progress', elapsedS: 2, savesState: false }]);
  });

  it('tells a payload it cannot read as unreadable, with the keys and no values', async () => {
    const [event] = await quitEvents({ elapsed_s: 'soon', saves_state: 'yes' });

    expect(event?.kind).toBe('invalid');
  });
});
