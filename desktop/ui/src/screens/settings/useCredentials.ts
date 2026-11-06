// What the system keyring says of the credentials the product uses (names only, never a value): read
// when the section opens, when the connection to the daemon changes, when the names the catalog's
// models refer to change, and whenever the screen has just stored or removed one. The keyring can wait for its owner to unlock it, so a read that is overtaken
// by a newer one is dropped.
import { useCallback, useEffect, useRef, useState } from 'react';

import type { CredentialsView } from '../../api';
import { useApi, useAppState } from '../../app/AppContext';

export interface Credentials {
  /** `null` while unread and when the read failed. */
  readonly view: CredentialsView | null;
  /** The first read has ended. */
  readonly loaded: boolean;
  /** The read itself failed (the shell did not answer), as opposed to a keyring that is locked. */
  readonly failed: boolean;
  /** Reads again. */
  readonly reload: () => void;
}

/** `names` are the credential names the catalog's models refer to, joined: a model that comes or goes asks again. */
export function useCredentials(names: string): Credentials {
  const api = useApi();
  const connection = useAppState((state) => state.connection);
  const [state, setState] = useState<{ view: CredentialsView | null; loaded: boolean; failed: boolean }>({ view: null, loaded: false, failed: false });
  const latest = useRef(0);
  const [again, setAgain] = useState(0);

  useEffect(() => {
    latest.current += 1;
    const mine = latest.current;
    api.credentials().then(
      (view) => {
        if (latest.current === mine) setState({ view, loaded: true, failed: false });
      },
      () => {
        if (latest.current === mine) setState({ view: null, loaded: true, failed: true });
      },
    );
    return () => {
      // A newer effect run bumps the counter itself; an unmount makes the answer unwanted too.
      latest.current += 1;
    };
  }, [api, connection, names, again]);

  const reload = useCallback(() => {
    setAgain((count) => count + 1);
  }, []);
  return { ...state, reload };
}
