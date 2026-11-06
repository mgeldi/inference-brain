import { describe, expect, it } from 'vitest';

import { issueKey, refusalKey, whereKey } from '../../../app/autostartWords';
import { type AutostartFacts, needsWrite, noteOf } from '../autostart';

const facts = (enabled: boolean, issue: AutostartFacts['autostart_issue'] = null, manual: AutostartFacts['autostart_manual'] = null): AutostartFacts => ({
  autostart_enabled: enabled,
  autostart_issue: issue,
  autostart_manual: manual,
});

const LINE = { list: 'hyprland', line: 'exec-once = /opt/ib/bin/ib app --autostart' } as const;

describe('what the last step claims of "Start at login"', () => {
  it('claims it only from the snapshot, which says on only while the product\'s own entry is in place', () => {
    expect(noteOf(facts(true), true, null)).toEqual({ kind: 'on' });
    expect(noteOf(facts(true), false, null)).toEqual({ kind: 'on' });
    expect(needsWrite(facts(true), true)).toBe(false);
  });

  it('takes the first run\'s default once, and never turns on what a person turned off', () => {
    expect(needsWrite(facts(false), true)).toBe(true);
    expect(noteOf(facts(false), true, null)).toEqual({ kind: 'pending' });
    expect(needsWrite(facts(false), false)).toBe(false);
    expect(noteOf(facts(false), false, null)).toEqual({ kind: 'none' });
  });

  it('writes an entry that is missing although the setting is on, on a second visit too', () => {
    expect(needsWrite(facts(false, 'missing'), false)).toBe(true);
    expect(noteOf(facts(false, 'missing'), false, null)).toEqual({ kind: 'pending' });
  });

  it('says a file the product did not make, a build folder and an entry the desktop switched off, and writes none', () => {
    for (const [issue, key] of [
      ['foreign_entry', 'settings.general.autostartForeign'],
      ['build_folder', 'settings.general.autostartBuildFolder'],
      ['disabled', 'settings.general.autostartDisabled'],
    ] as const) {
      expect(needsWrite(facts(false, issue), true)).toBe(false);
      expect(noteOf(facts(false, issue), true, null)).toEqual({ kind: 'said', key });
    }
  });

  it('says what its own request came to: written, refused with a sentence of its own, or failed', () => {
    expect(noteOf(facts(false), true, { ok: true })).toEqual({ kind: 'on' });
    expect(noteOf(facts(false), true, { ok: false, shell: 'autostart_foreign_entry' })).toEqual({ kind: 'said', key: 'settings.general.autostartForeign' });
    expect(noteOf(facts(false), true, { ok: false, shell: 'autostart_build_folder' })).toEqual({ kind: 'said', key: 'settings.general.autostartBuildFolder' });
    expect(noteOf(facts(false), true, { ok: false, shell: 'daemon' })).toEqual({ kind: 'failed' });
    expect(noteOf(facts(false), true, { ok: false, shell: undefined })).toEqual({ kind: 'failed' });
  });
});

describe('a session that runs no autostart entries', () => {
  it('does not claim that the app now starts with the session; it shows the line to add', () => {
    expect(noteOf(facts(true, null, LINE), true, null)).toEqual({ kind: 'manual', manual: LINE });
    expect(noteOf(facts(true, null, LINE), false, null)).toEqual({ kind: 'manual', manual: LINE });
    expect(noteOf(facts(false), true, { ok: true })).toEqual({ kind: 'on' });
    expect(noteOf(facts(true, null, LINE), true, { ok: true })).toEqual({ kind: 'manual', manual: LINE });
  });

  it('still writes the entry on the first run, and still leaves an explicit off alone', () => {
    expect(needsWrite(facts(false, null, LINE), true)).toBe(true);
    expect(noteOf(facts(false, null, LINE), true, null)).toEqual({ kind: 'pending' });
    expect(needsWrite(facts(false, null, LINE), false)).toBe(false);
    expect(noteOf(facts(false, null, LINE), false, null)).toEqual({ kind: 'none' });
  });

  it('keeps saying what went wrong with the entry itself', () => {
    expect(noteOf(facts(false, 'foreign_entry', LINE), true, null)).toEqual({ kind: 'said', key: 'settings.general.autostartForeign' });
    expect(noteOf(facts(false), true, { ok: false, shell: 'daemon' })).toEqual({ kind: 'failed' });
  });

  it('names the configuration the line belongs in', () => {
    expect(whereKey('hyprland')).toBe('settings.general.manualWhere.hyprland');
    expect(whereKey('hyprland_lua')).toBe('settings.general.manualWhere.hyprlandLua');
    expect(whereKey('sway')).toBe('settings.general.manualWhere.sway');
    expect(whereKey('niri')).toBe('settings.general.manualWhere.niri');
    expect(whereKey('other')).toBe('settings.general.manualWhere.other');
  });
});

describe('the words of a refused or unfinished "Start at login"', () => {
  it('maps the shell\'s words and the snapshot\'s issues to a sentence each', () => {
    expect(refusalKey('autostart_foreign_entry')).toBe('settings.general.autostartForeign');
    expect(refusalKey('autostart_build_folder')).toBe('settings.general.autostartBuildFolder');
    expect(refusalKey('daemon')).toBeNull();
    expect(refusalKey(null)).toBeNull();
    expect(issueKey('missing')).toBe('settings.general.autostartMissing');
  });
});
