import { describe, expect, it } from 'vitest';

import type { Dashboard, IbApi } from '../../api';
import { loadScenario } from '../../api/fixtureData';
import { crashAccessOf, crashModelNameOf, type CrashAccess } from '../crashGate';

// A "Why?" is offered only where the window has a crash folder to read: the daemon named one
// (`status.last_crash_log_dir`) and this shell can read crash folders (`api.crash`). The dialog is
// one for the window and is opened through the store, so every surface asks the same two questions
// of the same one place.

/** An `IbApi` of only the members the crash reads, and the calls the open made. */
function apiOf(fields: { readonly read?: boolean; readonly open?: boolean }): IbApi {
  const calls: string[] = [];
  const api = {
    ...(fields.read === true
      ? {
          crash: {
            summary: (path: string) =>
              Promise.resolve({ path, lines: [`0.243.050 E ggml_fill_tensor: model does not contain MTP layers (${path})`] }),
          },
        }
      : {}),
    shell: {
      ...(fields.open === true
        ? {
            openCrashFolder: (path: string): Promise<void> => {
              calls.push(path);
              return Promise.resolve();
            },
          }
        : {}),
    },
    calls,
  };
  return api as unknown as IbApi;
}

async function dashboardOf(name: 'failed' | 'ready'): Promise<Dashboard> {
  const scenario = await loadScenario(name);
  if (scenario.dashboard === null) throw new Error(`the ${name} scenario has no dashboard`);
  return scenario.dashboard;
}

/** The gate's answer, named: a scenario that stops naming a folder says so in the test, not in a cast. */
function accessOf(dashboard: Dashboard, api: IbApi): CrashAccess {
  const access = crashAccessOf(dashboard, api);
  if (access === null) throw new Error('the failed scenario names a crash folder this shell can read');
  return access;
}

describe('a "Why?" is offered only where there is a crash folder to read', () => {
  it('opens the crash folder the failed scenario names', async () => {
    const dashboard = await dashboardOf('failed');
    const access = accessOf(dashboard, apiOf({ read: true, open: true }));

    // The gate hands on the folder the daemon named, exactly as it is named, and that folder sits
    // below the product's own log directory: the gate invents nothing of its own.
    expect(access.path).toBe(dashboard.status.last_crash_log_dir);
    expect(access.path.startsWith(`${dashboard.status.log_dir ?? ''}/crashes/`)).toBe(true);
  });

  it('reads the lines of that folder through the shell’s reader', async () => {
    const dashboard = await dashboardOf('failed');
    const access = accessOf(dashboard, apiOf({ read: true, open: true }));
    const summary = await access.read.summary(access.path);

    expect(summary.path).toBe(access.path);
    expect(summary.lines.join(' ')).toContain('does not contain MTP layers');
  });

  it('offers nothing for a scenario that names no crash folder', async () => {
    const dashboard = await dashboardOf('ready');

    expect(crashAccessOf(dashboard, apiOf({ read: true, open: true }))).toBeNull();
  });

  it('offers nothing to a shell that cannot read a crash folder', async () => {
    const dashboard = await dashboardOf('failed');

    expect(crashAccessOf(dashboard, apiOf({ open: true }))).toBeNull();
    expect(crashAccessOf(dashboard, {} as IbApi)).toBeNull();
  });

  it('offers nothing before the daemon has answered', () => {
    expect(crashAccessOf(null, apiOf({ read: true, open: true }))).toBeNull();
  });

  it('offers nothing for a crash folder named as an empty path', async () => {
    const dashboard = await dashboardOf('failed');
    const blank = { ...dashboard, status: { ...dashboard.status, last_crash_log_dir: '' } };

    expect(crashAccessOf(blank, apiOf({ read: true, open: true }))).toBeNull();
  });

  it('opens the folder through the shell, and hides the action from a shell that cannot', async () => {
    const dashboard = await dashboardOf('failed');
    const api = apiOf({ read: true, open: true });
    const access = accessOf(dashboard, api);
    if (access.open === null) throw new Error('this shell opens a folder');

    await access.open(access.path);
    expect((api as unknown as { calls: string[] }).calls).toEqual([access.path]);

    const without = accessOf(dashboard, apiOf({ read: true }));
    expect(without.open).toBeNull();
  });
});

describe('the dialog knows which model a crash is about', () => {
  it('names the model the daemon says failed, by the name the catalog gives it', async () => {
    const dashboard = await dashboardOf('failed');
    const key = dashboard.status.recovery?.failed_model ?? '';
    const shown = dashboard.models.models.find((row) => row.key === key)?.display_name ?? '';

    expect(shown).not.toBe('');
    expect(crashModelNameOf(dashboard)).toBe(shown);
  });

  it('names it by its key when the catalog has no row for it, and says nothing when the daemon named no model', async () => {
    const dashboard = await dashboardOf('failed');
    const withoutRow = { ...dashboard, models: { ...dashboard.models, models: [] } };
    expect(crashModelNameOf(withoutRow)).toBe('aster-35b-a3b');

    const noModel = { ...dashboard, status: { ...dashboard.status, recovery: null, model: null } };
    expect(crashModelNameOf(noModel)).toBeNull();
  });

  it('says nothing for a dashboard that is not there', () => {
    expect(crashModelNameOf(null)).toBeNull();
  });
});
