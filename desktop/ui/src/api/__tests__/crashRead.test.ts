// The crash read of the seam: the shell's document, read once and tolerantly (`crash.ts`), and the
// fixture's answer of the one crash folder its scenario names (`fixtureCrash.ts`). The real read,
// with its folder rule and its byte bound, is the library's (`src/desktop/crash.rs`); what is pinned
// here is the contract the window's dialog is built on.
import { afterEach, describe, expect, it } from 'vitest';

import { IbError } from '../api';
import { CrashSummarySchema } from '../crash';
import { loadScenario } from '../fixtureData';
import { OPEN_CRASH_FOLDER_CALL } from '../fixtureCrash';
import { createFixtureApi, type FixtureApi } from '../fixtureApi';
import { parseFixtureOptions } from '../fixtureOptions';
import type { CrashApi } from '../crash';

const NAMED = '/var/log/inference-brain/logs/crashes/synthetic-crash';

let api: FixtureApi | null = null;

afterEach(() => {
  api?.fixture.dispose();
  api = null;
});

/** The fixture's crash door: a fixture build has one, and this test says so when it has not. */
function crashOf(fixture: FixtureApi): CrashApi {
  if (fixture.crash === undefined) throw new Error('the fixture answers crash folders');
  return fixture.crash;
}

async function open(scenario: string): Promise<FixtureApi> {
  api = await createFixtureApi(parseFixtureOptions(`?scenario=${scenario}`));
  return api;
}

async function refused(read: Promise<unknown>): Promise<IbError> {
  const failure = await read.then(
    () => null,
    (error: unknown) => error,
  );
  if (!(failure instanceof IbError)) throw new Error(`the read answered: ${String(failure)}`);
  return failure;
}

describe('the crash document of the shell', () => {
  it('is the folder and its lines, as the library answers them', () => {
    expect(CrashSummarySchema.parse({ path: NAMED, lines: [' E a line', 'main: exiting'] })).toEqual({
      path: NAMED,
      lines: [' E a line', 'main: exiting'],
    });
  });

  it('is read tolerantly: no list is no lines, no folder is no path, a line that is not text is dropped', () => {
    expect(CrashSummarySchema.parse({})).toEqual({ path: '', lines: [] });
    expect(CrashSummarySchema.parse({ path: null, lines: null })).toEqual({ path: '', lines: [] });
    expect(CrashSummarySchema.parse({ path: NAMED, lines: 'a whole document' })).toEqual({ path: NAMED, lines: [] });
    expect(CrashSummarySchema.parse({ path: NAMED, lines: ['kept', 7, null] })).toEqual({ path: NAMED, lines: ['kept'] });
  });
});

describe('the fixture answers the crash folder its scenario names', () => {
  it('answers the model whose file has no look-ahead head, in the order the backend wrote it', async () => {
    const { dashboard } = await loadScenario('failed');
    const named = dashboard?.status.last_crash_log_dir ?? '';
    expect(named).not.toBe('');

    const summary = await crashOf(await open('failed')).summary(named);
    expect(summary.path).toBe(named);
    expect(summary.lines.some((line) => line.includes('gguf_fill_tensor:'))).toBe(true);
    expect(summary.lines.some((line) => line.includes('does not contain MTP layers'))).toBe(true);
    expect(summary.lines.some((line) => line.includes('load_backend:'))).toBe(true);
    expect(summary.lines[summary.lines.length - 1]).toContain('main: exiting');
  });

  it('refuses a folder the daemon did not name, with the shell\'s word to branch on', async () => {
    const fixture = await open('failed');

    const failure = await refused(crashOf(fixture).summary('/var/log/inference-brain/logs/crashes/elsewhere'));
    expect(failure.shell).toBe('crash_path');
    expect(failure.message).not.toBe('');
  });

  it('answers nothing for a scenario that names no crash folder', async () => {
    const fixture = await open('ready');

    const failure = await refused(crashOf(fixture).summary(NAMED));
    expect(failure.shell).toBe('crash_path');
  });

  it('records the open of a crash folder, as the open of the logs is recorded', async () => {
    const fixture = await open('failed');

    await fixture.shell.openLogs();
    await fixture.shell.openCrashFolder(NAMED);
    expect(fixture.fixture.calls).toEqual(['shell.openLogs', OPEN_CRASH_FOLDER_CALL]);
  });
});
