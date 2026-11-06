import { describe, expect, it } from 'vitest';

import type { Notice } from '../../api';
import { INITIAL_STATE, reduce, toastOf, type AppState } from '../store';

// The crash dialog is one for the window and is mounted by the shell, so the toast, a card and
// Activity all open the same dialog: they ask the store for it. A notice of a model stopped from
// outside carries the offer to ask why; whether the offer can be taken (a crash folder exists, the
// shell reads crash folders) is decided where the toast is drawn, next to the dashboard.

function after(...actions: readonly import('../store').Action[]): AppState {
  return actions.reduce<AppState>(reduce, INITIAL_STATE);
}

describe('the window holds one open crash dialog', () => {
  it('has none open at the start', () => {
    expect(INITIAL_STATE.crash).toBeNull();
  });

  it('opens on the folder a surface named, and closes again', () => {
    const opened = after({ kind: 'show-crash', path: '/var/log/inference-brain/logs/crashes/1762224000000-aster-35b-a3b-pid4242' });

    expect(opened.crash).toBe('/var/log/inference-brain/logs/crashes/1762224000000-aster-35b-a3b-pid4242');

    const closed = after(
      { kind: 'show-crash', path: '/var/log/inference-brain/logs/crashes/1762224000000-aster-35b-a3b-pid4242' },
      { kind: 'hide-crash' },
    );
    expect(closed.crash).toBeNull();
  });

  it('keeps the dialog it has: an open one for the same folder changes nothing, and one surface cannot close another’s', () => {
    const path = '/var/log/inference-brain/logs/crashes/1762224000000-aster-35b-a3b-pid4242';
    const opened = after({ kind: 'show-crash', path });

    expect(reduce(opened, { kind: 'show-crash', path })).toBe(opened);
    expect(reduce(opened, { kind: 'hide-crash' }).crash).toBeNull();
    expect(reduce(INITIAL_STATE, { kind: 'hide-crash' })).toBe(INITIAL_STATE);
  });

  it('survives a dashboard that arrives while the dialog is open', () => {
    const path = '/var/log/inference-brain/logs/crashes/1762224000000-aster-35b-a3b-pid4242';
    const opened = after({ kind: 'show-crash', path }, { kind: 'connection', state: 'lost' });

    expect(opened.crash).toBe(path);
  });
});

describe('the toast of a model stopped outside offers the reason', () => {
  it('asks the window to open the crash dialog, as its one action', () => {
    const notice: Notice = { kind: 'model_stopped_from_outside', model: 'aster-35b-a3b' };

    expect(toastOf(notice)).toMatchObject({ kind: 'warn', title: 'notice.modelStoppedFromOutside', action: 'whyCrash' });
  });

  it('leaves every other toast as it was: no toast of its own takes the slot', () => {
    const notices: readonly Notice[] = [
      { kind: 'model_reloaded', model: 'aster-35b-a3b' },
      { kind: 'resume_gave_up', model: 'aster-35b-a3b' },
      { kind: 'daemon_stopped_by_user' },
      { kind: 'prefs_restored', path: '/opt/example/ui.toml' },
      { kind: 'token_regenerated' },
    ];

    for (const notice of notices) expect(toastOf(notice)?.action).toBeUndefined();
  });
});
