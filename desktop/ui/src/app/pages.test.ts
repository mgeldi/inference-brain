import { afterEach, beforeEach, expect, test, vi } from 'vitest';

import { warmPages } from './pages';

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal('window', { setTimeout: globalThis.setTimeout, clearTimeout: globalThis.clearTimeout });
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test('the pages load one after another once the window has settled, past one that fails', async () => {
  const asked: string[] = [];
  const page = (name: string, fails = false): { load: () => Promise<unknown> } => ({
    load: () => {
      asked.push(name);
      return fails ? Promise.reject(new Error(name)) : Promise.resolve();
    },
  });
  warmPages([page('a'), page('b', true), page('c')]);
  await vi.advanceTimersByTimeAsync(1000);
  expect(asked).toEqual([]);
  await vi.advanceTimersByTimeAsync(2000);
  expect(asked).toEqual(['a', 'b', 'c']);
});

test('a window that goes away loads nothing more', async () => {
  const load = vi.fn(() => Promise.resolve());
  const stop = warmPages([{ load }, { load }]);
  await vi.advanceTimersByTimeAsync(1650);
  expect(load).toHaveBeenCalledTimes(1);
  stop();
  await vi.advanceTimersByTimeAsync(5000);
  expect(load).toHaveBeenCalledTimes(1);
});
