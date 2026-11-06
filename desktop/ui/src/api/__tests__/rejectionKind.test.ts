import { describe, expect, it, vi } from 'vitest';

import { CATALOG_REFUSALS, IbError, catalogRefusalOf } from '../api';

// A rejected command carries `{ message, kind }` (desktop/src-tauri/src/commands/mod.rs). The page
// words a refusal by its `kind`, never by its `message`, which names sockets and paths.

let rejection: unknown = null;

vi.mock('@tauri-apps/api/event', () => ({ listen: () => Promise.resolve(() => undefined) }));
// The shell rejects with a plain object or a string, as Tauri does: not an Error.
vi.mock('@tauri-apps/api/core', () => ({
  // eslint-disable-next-line @typescript-eslint/prefer-promise-reject-errors
  invoke: () => Promise.reject(rejection),
}));

async function refusedBy(value: unknown): Promise<IbError> {
  rejection = value;
  const { createTauriApi } = await import('../tauriApi');
  const failure: unknown = await createTauriApi()
    .dispatch({ action: 'remove_runtime', id: 'x', delete_files: false })
    .then(
      () => null,
      (error: unknown) => error,
    );
  expect(failure).toBeInstanceOf(IbError);
  return failure as IbError;
}

describe('the_kind_of_a_rejected_command_reaches_the_page', () => {
  it('keeps the word of a catalog the shell will not write, beside the shell sentence', async () => {
    const failure = await refusedBy({ message: 'the daemon on /run/example/control.sock does not say its catalog', kind: 'catalog_foreign' });

    expect(failure.shell).toBe('catalog_foreign');
    expect(catalogRefusalOf(failure.shell)).toBe('catalog_foreign');
    expect(failure.kind).toBe('refused');
    expect(failure.message).toContain('does not say its catalog');
  });

  it('knows the six words of the shell, and no other', () => {
    expect(CATALOG_REFUSALS).toEqual(['catalog_foreign', 'catalog_file', 'daemon_silent', 'catalog_moved', 'catalog_missing', 'catalog_unconfigured']);
    expect(catalogRefusalOf('daemon')).toBeNull();
    expect(catalogRefusalOf('catalog')).toBeNull();
    expect(catalogRefusalOf(null)).toBeNull();
  });

  it('keeps any other word as it came, and has none for a rejection that sends none', async () => {
    expect((await refusedBy({ message: 'busy', kind: 'daemon' })).shell).toBe('daemon');
    expect((await refusedBy('a bare string')).shell).toBeNull();
    expect((await refusedBy({ message: 'no kind' })).shell).toBeNull();
    expect((await refusedBy({ message: 'odd kind', kind: 7 })).shell).toBeNull();
  });
});
