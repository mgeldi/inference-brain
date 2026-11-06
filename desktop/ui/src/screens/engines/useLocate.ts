// The adopt dialog's look in a folder: the library finds the engine's server program in the folder
// the person picked and reads its version (`api.locate`, `src/product/locate_runtime.rs`). One look
// runs at a time as far as the dialog can tell: a look that is asked for while an older one is still
// out replaces it, and the answer of the older one is dropped, so a quick second pick never ends up
// showing the first folder's programs.
//
// A look that answers `waiting` (the background service has not settled, so no program was run to read
// the version) is not left at that: when what the window knows about the service changes, the same
// look runs again by itself, once per change, and the answer replaces the old one quietly.
import { useCallback, useEffect, useRef, useState } from 'react';

import { useApi, useAppState } from '../../app/AppContext';
import type { AppState } from '../../app/store';
import type { LocatedRuntime } from '../../api/locate';

export type Look =
  | { readonly kind: 'idle' }
  | { readonly kind: 'looking'; readonly path: string }
  | { readonly kind: 'done'; readonly path: string; readonly found: LocatedRuntime }
  | { readonly kind: 'failed'; readonly path: string };

export interface Locator {
  /** Whether this build of the shell can look in a folder at all; if not, the dialog asks for the file. */
  readonly available: boolean;
  readonly look: Look;
  /** Looks at `path` for the program of `backend`; resolves with the answer, `null` when it failed or was replaced. */
  readonly run: (backend: string, path: string) => Promise<LocatedRuntime | null>;
}

/**
 * What the window knows about the background service, as a word that changes when the knowledge does: the
 * shell's connection word, and whether a dashboard has come. Not the dashboard itself, which is new at
 * every poll.
 */
export function serviceOf(state: Pick<AppState, 'connection' | 'dashboard'>): string {
  return `${state.connection}:${state.dashboard === null ? 'none' : 'seen'}`;
}

/**
 * Whether a look that was held back for the service (`waiting`) is due again: it was answered while the
 * window knew the service as `heldAt`, and it knows it differently now. `null` when no look is waiting.
 */
export function lookAgain(heldAt: string | null, service: string): boolean {
  return heldAt !== null && heldAt !== service;
}

/**
 * The locator of the adopt dialog. `onAgain` takes the answer of a look the hook ran again on its own, after
 * a `waiting` answer and a change in what the window knows about the service (see [`lookAgain`]).
 */
export function useLocator(onAgain: (answer: LocatedRuntime) => void = () => undefined): Locator {
  const api = useApi();
  const locate = api.locate;
  const service = useAppState(serviceOf);
  const [look, setLook] = useState<Look>({ kind: 'idle' });
  /** What the window knew of the service when the newest look that came back `waiting` was asked; `null` when none did. */
  const [heldAt, setHeldAt] = useState<string | null>(null);
  const latest = useRef(0);
  const mounted = useRef(true);
  const last = useRef<{ readonly backend: string; readonly path: string } | null>(null);
  const serviceNow = useRef(service);
  const again = useRef(onAgain);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  useEffect(() => {
    serviceNow.current = service;
    again.current = onAgain;
  });

  /** One look; a quiet one (the repeat) does not show "looking" and keeps what is drawn until the answer comes. */
  const search = useCallback(
    async (backend: string, path: string, quiet: boolean): Promise<LocatedRuntime | null> => {
      if (locate === undefined) return null;
      const mine = ++latest.current;
      last.current = { backend, path };
      // What the window knew of the service when the question went out: a change while it was out counts.
      const askedAt = serviceNow.current;
      if (!quiet) setLook({ kind: 'looking', path });
      try {
        const found = await locate.runtime(backend, path);
        if (!mounted.current || mine !== latest.current) return null;
        setLook({ kind: 'done', path, found });
        setHeldAt(found.version_held === 'waiting' ? askedAt : null);
        return found;
      } catch {
        // What the system said is in the shell's log; the dialog says a sentence of its own.
        if (!mounted.current || mine !== latest.current) return null;
        setLook({ kind: 'failed', path });
        setHeldAt(null);
        return null;
      }
    },
    [locate],
  );

  const run = useCallback((backend: string, path: string) => search(backend, path, false), [search]);

  // The service was not settled when the program was looked at, and it is known differently now: look again.
  useEffect(() => {
    const repeat = last.current;
    if (!lookAgain(heldAt, service) || repeat === null) return;
    void search(repeat.backend, repeat.path, true).then((answer) => {
      if (answer !== null) again.current(answer);
    });
  }, [heldAt, service, search]);

  return { available: locate !== undefined, look, run };
}

/** `path` as the folder `root` shows it: without the folder in front, when it starts there. */
export function shownBelow(path: string, root: string): string {
  for (const separator of ['/', '\\']) {
    const prefix = root.endsWith(separator) ? root : `${root}${separator}`;
    if (path.startsWith(prefix)) return path.slice(prefix.length);
  }
  return path;
}
