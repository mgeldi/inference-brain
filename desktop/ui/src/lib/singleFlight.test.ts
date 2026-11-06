import { describe, expect, it, vi } from 'vitest';

import { createSingleFlight } from './singleFlight';

/** A task that ends when the test says. */
function gate(): { readonly task: () => Promise<void>; readonly open: () => void; readonly started: () => number } {
  let release: () => void = () => undefined;
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  let count = 0;
  return {
    task: async () => {
      count += 1;
      await held;
    },
    open: release,
    started: () => count,
  };
}

describe('one_action_at_a_time_per_key', () => {
  it('starts the task at once and refuses a second press of the key before anything was awaited', async () => {
    const flight = createSingleFlight();
    const first = gate();
    const second = gate();

    // Two presses in the same turn of the event loop: no render, no await between them.
    const one = flight.run('wizard:llama-cpp', first.task);
    const two = flight.run('wizard:llama-cpp', second.task);

    expect(flight.busy('wizard:llama-cpp')).toBe(true);
    expect(await two).toBe(false);
    expect(second.started()).toBe(0);
    first.open();
    expect(await one).toBe(true);
    expect(first.started()).toBe(1);
  });

  it('lets another key run beside it, and the same key again once the first ended', async () => {
    const flight = createSingleFlight();
    const first = gate();
    const beside = gate();

    const one = flight.run('a', first.task);
    const other = flight.run('b', beside.task);
    expect(beside.started()).toBe(1);
    first.open();
    beside.open();
    expect(await one).toBe(true);
    expect(await other).toBe(true);

    expect(flight.busy('a')).toBe(false);
    expect(await flight.run('a', () => Promise.resolve())).toBe(true);
  });

  it('frees the key when the task throws, says so on the console, and still resolves', async () => {
    const flight = createSingleFlight();
    const said = vi.spyOn(console, 'error').mockImplementation(() => undefined);

    const ran = await flight.run('a', () => {
      throw new Error('boom');
    });

    expect(ran).toBe(true);
    expect(said).toHaveBeenCalledTimes(1);
    expect(flight.busy('a')).toBe(false);
    expect(await flight.run('a', () => Promise.resolve())).toBe(true);
    said.mockRestore();
  });
});
