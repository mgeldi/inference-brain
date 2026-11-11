// PL1: the words of a strict check's row, by the code the report carries. A German page shows no
// English sentence the window owns; the English value stays the check's own words for that kind, and
// a reason the window has no words for stands as the check wrote it, behind a lead.
import { describe, expect, it } from 'vitest';

import { createI18n } from '../../../i18n';
import { issuesOf, modelIssues, type DoctorReport, type ModelIssue } from '../doctor';
import { REASON_KEYS, reasonWords } from '../reasonWords';

const en = createI18n('en');
const de = createI18n('de');

/** The report of a strict check, as the product snapshot carries it: the line and the rows. */
function report(issues: DoctorReport['issues'], output: string): DoctorReport {
  return { valid: false, checks: [{ name: 'catalog', passed: false, detail: output }], output, issues };
}

function row(issues: readonly ModelIssue[], index: number): ModelIssue {
  const issue = issues[index];
  if (issue === undefined) throw new Error(`the report answers no row ${String(index)}`);
  return issue;
}

const VERDICT =
  'error: doctor validation failed: aster: model `aster` backend executable missing or not executable: /runtimes/llama-cpp/server; '
  + 'cinder: model `cinder` requires a model file: /models/cinder.gguf; '
  + 'borealis: worker pool entry: entry is not a model of the catalog';

const ROWS = [
  { model: 'aster', code: 'executable_missing', path: '/runtimes/llama-cpp/server', text: 'model `aster` backend executable missing or not executable: /runtimes/llama-cpp/server' },
  { model: 'cinder', code: 'model_file_missing', path: '/models/cinder.gguf', text: 'model `cinder` requires a model file: /models/cinder.gguf' },
  { model: 'borealis', code: 'worker_pool', path: null, text: 'worker pool entry: entry is not a model of the catalog' },
];

describe('the strict check’s rows in the window’s language', () => {
  it('reads the report’s own rows, with the code beside each', () => {
    const issues = issuesOf(report(ROWS, VERDICT));

    expect(issues.map((issue) => [issue.model, issue.code])).toEqual([
      ['aster', 'executable_missing'],
      ['cinder', 'model_file_missing'],
      ['borealis', 'worker_pool'],
    ]);
    expect(row(issues, 0).path).toBe('/runtimes/llama-cpp/server');
  });

  it('words a code it knows: the English stays the check’s own words, the German is German', () => {
    const issues = issuesOf(report(ROWS, VERDICT));
    const executable = row(issues, 0);
    const file = row(issues, 1);

    // The English value is a fragment of the check's own sentence: nothing is reworded.
    expect(reasonWords(en, executable)).toBe('backend executable missing or not executable');
    expect(executable.reason).toContain(reasonWords(en, executable));
    expect(reasonWords(en, file)).toBe('requires a model file');
    expect(file.reason).toContain(reasonWords(en, file));
    // The German page answers in German and shows no English sentence of its own.
    expect(reasonWords(de, file)).toBe('Eine Modelldatei wird gebraucht');
    expect(reasonWords(de, executable)).toBe('Das Engine-Programm fehlt oder ist nicht ausführbar');
    expect(reasonWords(de, file)).not.toContain('requires a model file');
  });

  it('words the missing-kernel refusal in both languages', () => {
    const kernels = row(issuesOf(report([{ model: 'ember', code: 'kernels_not_cached', path: null, text: 'model `ember`: this engine version ships no prebuilt kernel for this model (k), and it cannot build one' }], VERDICT)), 0);

    expect(reasonWords(en, kernels)).toContain('ships no prebuilt kernel for this model');
    expect(reasonWords(de, kernels)).toContain('vorkompilierten GPU-Kernel');
    const off = row(issuesOf(report([{ model: 'ember', code: 'kernels_jit_off', path: null, text: 'model `ember`: building is switched off' }], VERDICT)), 0);
    expect(reasonWords(en, off)).toContain('switched off');
    expect(reasonWords(de, off)).toContain('FREETOKEN_DISABLE_JIT');
  });

  it('leads a reason it has no words for, in both languages', () => {
    const pool = row(issuesOf(report(ROWS, VERDICT)), 2);

    expect(reasonWords(en, pool)).toBe(`The check says: ${pool.reason}`);
    expect(reasonWords(de, pool)).toBe(`Meldung der Prüfung: ${pool.reason}`);
  });

  it('has a German value for every code it maps, and no placeholders to fill', () => {
    for (const [code, key] of Object.entries(REASON_KEYS)) {
      const english = en.t(key);
      const german = de.t(key);

      expect(german.trim(), code).not.toBe('');
      expect(german, code).not.toBe(english);
      expect(german.includes('{'), code).toBe(false);
    }
  });

  it('falls back to the verdict’s text, with no code, when a report of an older shell carries no rows', () => {
    const issues = issuesOf(report([], VERDICT));

    expect(issues).toEqual(modelIssues(report([], VERDICT)));
    expect(row(issues, 0).code).toBeUndefined();
    expect(reasonWords(en, row(issues, 0))).toBe('The check says: backend executable missing or not executable');
    expect(reasonWords(de, row(issues, 0))).toContain('Meldung der Prüfung:');
  });

  it('words the two model-file kinds apart, so a directory is never called a file', () => {
    const issues = issuesOf(
      report(
        [
          { model: 'a', code: 'model_file_missing', path: '/models/a.gguf', text: 'model `a` requires a model file: /models/a.gguf' },
          { model: 'b', code: 'model_directory_missing', path: '/models/b', text: 'model `b` requires a model directory: /models/b' },
        ],
        'error: doctor validation failed: …',
      ),
    );

    expect(reasonWords(de, row(issues, 0))).toBe('Eine Modelldatei wird gebraucht');
    expect(reasonWords(de, row(issues, 1))).toBe('Ein Modellordner wird gebraucht');
    expect(reasonWords(en, row(issues, 1))).toBe('requires a model directory');
  });
});
