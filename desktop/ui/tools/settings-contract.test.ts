import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';

import { DIAGNOSTICS_NOTICE } from '../src/api/diagnostics.ts';
import { en } from '../src/i18n/index.ts';
import { DEFAULTS, KEYS, NEXT_START_KEYS, RESTART_KEYS } from '../src/screens/settings/model.ts';

// The Settings screen's ties to the documents it must agree with: the catalog reference of
// docs/configuration.md and the diagnostic package's own sentences in its Rust source.

describe('settings_keys_are_the_documented_ones', () => {
  const docs = readFileSync(new URL('../../../docs/configuration.md', import.meta.url), 'utf8');

  it('has a row in docs/configuration.md for every catalog key the screen writes', () => {
    const missing = Object.values(KEYS).filter((key) => !docs.includes(`| \`${key}\` |`));

    expect(missing).toEqual([]);
  });

  it('marks as "restart needed" exactly the keys the documentation says are read when the daemon starts', () => {
    const rows = docs.split('\n').filter((line) => line.startsWith('| `'));
    const readAtStart = (key: string): boolean => (rows.find((row) => row.startsWith(`| \`${key}\` |`)) ?? '').includes('It is read when the daemon starts');

    for (const key of [KEYS.dwell, KEYS.perMinute, KEYS.maxBody, KEYS.loadLast]) {
      expect(RESTART_KEYS.has(key)).toBe(true);
      expect(readAtStart(key)).toBe(true);
    }
    expect(RESTART_KEYS.has(KEYS.port)).toBe(false);
    expect(RESTART_KEYS.has(KEYS.promptCache)).toBe(false);
    expect(RESTART_KEYS.has(KEYS.approvalPort)).toBe(false);
  });

  it('marks as "at the next model start" exactly the keys the documentation says take effect there', () => {
    const rows = docs.split('\n').filter((line) => line.startsWith('| `'));
    const atNextStart = (key: string): boolean => (rows.find((row) => row.startsWith(`| \`${key}\` |`)) ?? '').includes('takes effect at the next start of a model');

    for (const key of NEXT_START_KEYS) expect(atNextStart(key)).toBe(true);
    expect([...NEXT_START_KEYS]).toEqual([KEYS.port]);
    // Every other key the screen writes says something else about when it is read.
    for (const key of Object.values(KEYS).filter((name) => !NEXT_START_KEYS.has(name))) expect(atNextStart(key), key).toBe(false);
    // default_port is read when a launch is built: a restart is not what it waits for.
    const port = rows.find((row) => row.startsWith(`| \`${KEYS.port}\` |`)) ?? '';
    expect(port).not.toContain('It is read when the daemon starts');
  });

  it('uses the defaults of the documentation', () => {
    expect(DEFAULTS).toMatchObject({ dwellSecs: 30, perMinute: 6, maxBodyMib: 64, approvalPort: 8091, hookTimeoutMs: 15_000, promptCache: true, loadLast: false });
    const row = docs.split('\n').find((line) => line.startsWith(`| \`${KEYS.loadLast}\` |`)) ?? '';
    expect(row).toMatch(/\| boolean \| no \| `false` \|/);
  });
});

describe('diagnostics_export_asks_for_a_destination_and_reports_the_path', () => {
  it('says what the export itself says about the redaction, and lists what it does not cover', () => {
    expect(en.settings.diagnostics.notice).toBe(DIAGNOSTICS_NOTICE);
    const rust = readFileSync(new URL('../../../src/product/service/diagnostics.rs', import.meta.url), 'utf8');
    const covered = [en.settings.diagnostics.notCovered1, en.settings.diagnostics.notCovered2, en.settings.diagnostics.notCovered3, en.settings.diagnostics.notCovered4];

    for (const sentence of covered) {
      // The package's own list has no capital and no full stop; the window's is a sentence.
      expect(rust).toContain(`${sentence.charAt(0).toLowerCase()}${sentence.slice(1, -1)}`);
    }
  });
});
