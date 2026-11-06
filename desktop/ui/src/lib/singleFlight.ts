// One action at a time per key. A button that starts work which takes a moment must not start it
// twice: React state (`busy`) only blocks the next click after the next render, and a refusal can
// come back before that. The set here changes synchronously, before the first `await`, so the second
// press of the same key finds the first still in flight, whatever the page has drawn.
import { useRef } from 'react';

export interface SingleFlight {
  /**
   * Runs `task` unless a task of the same `key` is in flight. Resolves with `true` after it ran and
   * with `false`, at once and without running it, when the key was taken. It never rejects: a task
   * that throws is a bug of the page, said on the console, and its key is free again.
   */
  readonly run: (key: string, task: () => Promise<void>) => Promise<boolean>;
  /** Whether a task of `key` is in flight. */
  readonly busy: (key: string) => boolean;
}

export function createSingleFlight(): SingleFlight {
  const inFlight = new Set<string>();
  return {
    run: async (key, task) => {
      if (inFlight.has(key)) return false;
      inFlight.add(key);
      try {
        await task();
      } catch (failure) {
        console.error(`single-flight task "${key}" failed`, failure);
      } finally {
        inFlight.delete(key);
      }
      return true;
    },
    busy: (key) => inFlight.has(key),
  };
}

/** The guard of a component: one set for its life. */
export function useSingleFlight(): SingleFlight {
  const guard = useRef<SingleFlight | null>(null);
  guard.current ??= createSingleFlight();
  return guard.current;
}
