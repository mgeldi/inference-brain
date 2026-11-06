import { describe, expect, it } from 'vitest';

import { doctorEffect, FIXTURE_FIX_DETAIL } from '../../../api/fixtureDoctor';
import { loadScenario } from '../../../api/fixtureData';
import { createI18n } from '../../../i18n';
import { checkAction, extraOf, modelIssues, reportAfter, rowsOf, type DoctorReport } from '../doctor';
import type { Outcome } from '../useAction';

// How the configuration check is read: which report an ended job produced, and the rows it is drawn as.

const PASSED: Outcome = { ok: true, message: null, result: null };

function report(change: Partial<DoctorReport> = {}): DoctorReport {
  // `issues` is the strict check's rows as data (PL1); a report of a plain check carries none.
  return { valid: true, checks: [{ name: 'catalog', passed: true, detail: 'catalog loaded' }], output: '', issues: [], ...change };
}

describe('the strict check\'s text as one row per model', () => {
  // The doctor's verdict, as `doctor::DoctorError::Validation` writes it and `preflight` stores it:
  // one line, every failing model named, the failures joined by "; ".
  const THREE = report({
    valid: false,
    checks: [{ name: 'catalog', passed: false, detail: 'error: doctor validation failed: aster: model `aster` backend executable missing or not executable: /home/user/runtimes/llama-cpp/b1/llama-server; borealis: model `borealis` worker pool entry is not a model of the catalog; cinder: model `cinder` artifact missing: ~/.models/cinder/' }],
    output:
      'error: doctor validation failed: aster: model `aster` backend executable missing or not executable: /home/user/runtimes/llama-cpp/b1/llama-server; ' +
      'borealis: model `borealis` worker pool entry is not a model of the catalog; ' +
      'cinder: model `cinder` artifact missing: ~/.models/cinder/',
  });

  it('is one row per model, with the reason and the path the reason names', () => {
    expect(modelIssues(THREE)).toEqual([
      { model: 'aster', reason: 'backend executable missing or not executable', path: '/home/user/runtimes/llama-cpp/b1/llama-server' },
      { model: 'borealis', reason: 'worker pool entry is not a model of the catalog', path: null },
      { model: 'cinder', reason: 'artifact missing', path: '~/.models/cinder/' },
    ]);
  });

  it('is no rows at all for any other text, so the plain check keeps the lines it always showed', () => {
    expect(modelIssues(report())).toEqual([]);
    expect(modelIssues(report({ valid: false, output: 'No model is configured yet.' }))).toEqual([]);
    // A line that is not of the shape in the middle of the text: the whole text stays unparseable,
    // because half a list of models is a list a person cannot trust.
    expect(modelIssues(report({ output: 'error: doctor validation failed: a: model `a` is fine; the rest of the run' }))).toEqual([
      { model: 'a', reason: 'is fine', path: null },
    ]);
  });

  it('reads a Windows path as the path it is', () => {
    const windows = report({
      output: 'error: doctor validation failed: aster: model `aster` backend executable missing or not executable: C:\\runtimes\\llama-cpp\\llama-server.exe',
    });
    expect(modelIssues(windows)).toEqual([
      { model: 'aster', reason: 'backend executable missing or not executable', path: 'C:\\runtimes\\llama-cpp\\llama-server.exe' },
    ]);
  });

  it('is no rows for the report the fixture answers without `?doctor=validation`', async () => {
    const scenario = await loadScenario('ready');
    const effect = doctorEffect({ ...scenario.product, doctor: null }, { action: 'preflight', model: null, strict: true });
    // The fixture's plain strict report is the invented machine's three lines, not the doctor's one
    // verdict sentence; `?doctor=validation` is the shape, and the e2e spec reads it there.
    expect(modelIssues(effect.product.doctor ?? report())).toEqual([]);
    expect(rowsOf(effect.product.doctor ?? report())).toHaveLength(3);
  });
});

describe('the action each button sends', () => {
  it('checks the default configuration, or every model strictly', () => {
    expect(checkAction(false)).toEqual({ action: 'preflight', model: null, strict: false });
    expect(checkAction(true)).toEqual({ action: 'preflight', model: null, strict: true });
  });
});

describe('which report a check produced', () => {
  it('is the snapshot\'s report when the check passed', () => {
    const passed = report();
    expect(reportAfter(PASSED, passed)).toBe(passed);
  });

  it('is the snapshot\'s report when the check found something: its job failed with the report\'s output', () => {
    const found = report({ valid: false, output: 'model x: no engine' });
    expect(reportAfter({ ok: false, message: 'model x: no engine', result: null }, found)).toBe(found);
  });

  it('is none when the job failed for another reason, even if an older report is still there', () => {
    const older = report({ valid: false, output: 'model x: no engine' });
    expect(reportAfter({ ok: false, message: 'the app is not allowed to do this', result: null }, older)).toBeNull();
    expect(reportAfter({ ok: false, message: null, result: null }, report({ valid: false, output: '' }))).toBeNull();
  });

  it('is none when the snapshot holds no report', () => {
    expect(reportAfter(PASSED, null)).toBeNull();
    expect(reportAfter({ ok: false, message: 'x', result: null }, null)).toBeNull();
  });
});

describe('the rows of a report', () => {
  it('is one row per check with PASS and FIX as the status, and the doctor\'s own words', () => {
    const mixed = report({
      valid: false,
      checks: [
        { name: 'catalog', passed: true, detail: 'catalog loaded' },
        { name: 'model b', passed: false, detail: ' engine missing\n' },
      ],
      output: 'engine missing',
    });
    expect(rowsOf(mixed)).toEqual([
      { status: 'pass', name: 'catalog', detail: 'catalog loaded' },
      { status: 'fix', name: 'model b', detail: 'engine missing' },
    ]);
  });

  it('shows the output once: not again when a row already says it', () => {
    expect(extraOf(report({ valid: false, checks: [{ name: 'catalog', passed: false, detail: 'no model' }], output: 'no model' }))).toBe('');
    expect(extraOf(report({ output: '' }))).toBe('');
    expect(extraOf(report({ output: '  more text from the doctor ' }))).toBe('more text from the doctor');
  });
});

describe('the report the fixture makes', () => {
  it('has two rows that are fine and one that needs a fix, and fails the job with the doctor\'s output', async () => {
    const { product } = await loadScenario('ready');
    for (const strict of [false, true]) {
      const effect = doctorEffect(product, { action: 'preflight', model: null, strict });
      const rows = effect.product.doctor === null ? [] : rowsOf(effect.product.doctor);
      expect(rows.map((row) => row.status)).toEqual(['pass', 'pass', 'fix']);
      expect(rows[2]?.detail).toBe(FIXTURE_FIX_DETAIL);
      expect(effect.error).toBe(FIXTURE_FIX_DETAIL);
      expect(reportAfter({ ok: false, message: effect.error, result: null }, effect.product.doctor)).toBe(effect.product.doctor);
    }
  });

  it('is the service\'s one line for a catalog with no model', async () => {
    const { product } = await loadScenario('empty');
    expect(product.catalog.configured).toBe(false);
    const effect = doctorEffect(product, { action: 'preflight', model: null, strict: false });
    expect(effect.product.doctor?.checks).toHaveLength(1);
    expect(effect.error).toBe('No model is configured yet.');
  });
});

describe('the words of the row', () => {
  it('names the check, its two buttons and the two statuses in both languages', () => {
    const en = createI18n('en');
    const de = createI18n('de');
    expect([en.t('settings.diagnostics.check.title'), en.t('settings.diagnostics.check.run'), en.t('settings.diagnostics.check.runStrict')]).toEqual([
      'Check configuration',
      'Check',
      'Check every model strictly',
    ]);
    expect([de.t('settings.diagnostics.check.title'), de.t('settings.diagnostics.check.run'), de.t('settings.diagnostics.check.runStrict')]).toEqual([
      'Konfiguration prüfen',
      'Prüfen',
      'Alle Modelle streng prüfen',
    ]);
    expect([en.t('settings.diagnostics.check.ok'), en.t('settings.diagnostics.check.fix')]).toEqual(['OK', 'Needs a fix']);
    expect([de.t('settings.diagnostics.check.ok'), de.t('settings.diagnostics.check.fix')]).toEqual(['OK', 'Muss behoben werden']);
  });
});
