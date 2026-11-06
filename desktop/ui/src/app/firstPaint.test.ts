import { describe, expect, it, vi } from 'vitest';

import { reportFirstPaint } from './firstPaint';

/** A scheduler that holds its callbacks until the test runs a frame. */
function frames() {
  const waiting: (() => void)[] = [];
  return {
    schedule: (callback: () => void) => waiting.push(callback),
    run: () => {
      const now = waiting.splice(0);
      for (const callback of now) callback();
    },
  };
}

/** Lets the promise chain of the report run. */
async function settle(): Promise<void> {
  for (let turn = 0; turn < 5; turn += 1) await Promise.resolve();
}

describe('the first-paint report', () => {
  it('reaches the shell after the second frame and not before', async () => {
    const appReady = vi.fn(() => Promise.resolve());
    const loop = frames();
    const done = reportFirstPaint({ shell: { appReady } }, loop.schedule);

    await settle();
    expect(appReady).not.toHaveBeenCalled();
    loop.run();
    await settle();
    expect(appReady).not.toHaveBeenCalled();
    loop.run();
    await done;

    expect(appReady).toHaveBeenCalledTimes(1);
  });

  it('never reports for a page that gets no frame', async () => {
    const appReady = vi.fn(() => Promise.resolve());
    const loop = frames();
    void reportFirstPaint({ shell: { appReady } }, loop.schedule);

    await settle();
    await settle();

    expect(appReady).not.toHaveBeenCalled();
  });

  it('passes on a shell that cannot take the report, for the caller to decide', async () => {
    const loop = frames();
    const failing = reportFirstPaint(
      { shell: { appReady: () => Promise.reject(new Error('no shell')) } },
      loop.schedule,
    );
    const outcome = expect(failing).rejects.toThrow('no shell');

    await settle();
    loop.run();
    await settle();
    loop.run();

    await outcome;
  });
});
