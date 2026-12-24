import { describe, expect, it } from 'vitest';

import type { ModelRow } from '../../../api';
import { createI18n } from '../../../i18n';
import { headStartOf } from '../../model-detail/headStart';
import { faultOf, holderOf } from '../addModel';
import { finishDraft, finishFailureOf, strataRefusalOf } from '../finishSetup';
import { fitOf, type Machine } from '../fit';
import { refusalWords } from '../loadModel';
import { readinessOf } from '../pick';
import type { ModelItem } from '../items';
import { actionOf, verdictOf } from '../words';

// A file that is no whole model is a card that needs attention, is no start
// target and has no start; the add and the start say what is wrong in the window's own words.

const MACHINE: Machine = { gpuMib: 32768, budgetMib: 31744, ramBytes: 64 * 1024 ** 3 };

function row(change: Partial<ModelRow>): ModelRow {
  const base = { key: 'leer', display_name: 'leer', availability: 'available', available: true, artifact_available: true, artifact_bytes: 0, model_ref: null, fit: null };
  return { ...base, ...change } as unknown as ModelRow;
}

describe('a model file that is no whole model', () => {
  it('is drawn as damaged, is not ready and offers no start', () => {
    const fit = fitOf(row({}), MACHINE, false, 'empty');
    expect(fit.kind).toBe('damaged');
    const item = { key: 'leer', archived: false, live: null, approval: false, download: null, fit, row: row({}) } as unknown as ModelItem;
    const live = { model: null, kind: 'idle' } as unknown as Parameters<typeof actionOf>[1];
    expect(actionOf(item, live)).toEqual({ kind: 'none' });
    expect(readinessOf(item, 'start')).toEqual({ ready: false, why: 'file' });
    expect(readinessOf(item, 'assign')).toEqual({ ready: false, why: 'file' });
    expect(verdictOf(item, createI18n('de')).label).toBe('Die Modelldatei ist beschädigt oder kein Modell');
  });

  it('keeps the served verdict for a file that holds, and "not on this PC" for one that is gone', () => {
    expect(fitOf(row({}), MACHINE, false, null).kind).toBe('unknown');
    expect(fitOf(row({ availability: 'missing' }), MACHINE, false, 'empty').kind).toBe('not-here');
  });

  it('has no start on its page, nor has a card whose file is gone', () => {
    const page = { thisRuns: false, otherRuns: true, dirty: false, pending: false, canApply: true };
    expect(headStartOf({ ...page, unusableFile: true })).toEqual({ kind: 'none' });
    expect(headStartOf(page).kind).toBe('switch');
  });
});

describe('a card its engine cannot start as it is set up (the colleague’s rows)', () => {
  it('says why and the way out, in both languages, with no start: a Strata row without its pack (finished in one press), an Edge0 folder without its files', () => {
    const live = { model: null, kind: 'idle' } as unknown as Parameters<typeof actionOf>[1];
    for (const [fault, de, en] of [
      ['model_needs_preparing', 'braucht das Modell vorbereitet', 'needs the model prepared'],
      ['member_missing', 'kein vollständiger Modellordner', 'no complete model folder'],
    ] as const) {
      const fit = fitOf(row({}), MACHINE, false, fault);
      expect(fit.kind).toBe('damaged');
      const item = { key: 'q2-0-2', archived: false, live: null, approval: false, download: null, fit, row: row({ backend_kind: 'strata' }) } as unknown as ModelItem;
      expect(actionOf(item, live)).toEqual({ kind: fault === 'model_needs_preparing' ? 'finish' : 'fault' });
      expect(readinessOf(item, 'start')).toEqual({ ready: false, why: 'file' });
      expect(verdictOf(item, createI18n('de')).label).toContain(de);
      expect(verdictOf(item, createI18n('en')).label).toContain(en);
      expect(verdictOf(item, createI18n('de')).label).not.toContain('Noch nicht bewertet');
    }
  });
});

describe('the words of a refusal', () => {
  it('reads the fault of a refused add, and nothing else as one', () => {
    expect(faultOf({ error_code: 'model_file_unsound', fault: 'truncated' })).toBe('truncated');
    expect(faultOf({ error_code: 'model_file_unsound', fault: 'unknown-word' })).toBeNull();
    expect(faultOf({ error_code: 'model_file_taken', model: 'qwen' })).toBeNull();
    expect(holderOf({ error_code: 'model_file_taken', model: 'qwen' })).toBe('qwen');
    expect(createI18n('de').t('models.addSheet.unsound.not_gguf')).toContain('kein GGUF-Modell');
  });

  it('says a refused start in the window language without the path, and that nothing was stopped', () => {
    expect(refusalWords('model_file_gone', 'model `x` requires a model file: D:\\models\\x.gguf')).toBe('models.refused.gone');
    expect(refusalWords('model_file_unsound', 'x')).toBe('models.refused.damaged');
    expect(refusalWords('member_missing', 'x')).toBe('models.refused.member');
    expect(refusalWords('model_loading_paused', 'x')).toBe('models.refused.paused');
    expect(refusalWords(null, '')).toBe('models.refused.none');
    expect(refusalWords(null, 'busy')).toBe('models.refused.reason');
    const de = createI18n('de');
    expect(de.t('models.refused.gone')).toContain('Es wurde nichts angehalten');
    expect(de.t('models.refused.gone')).not.toContain('D:');
  });
});

describe('a Strata card finished in one press', () => {
  it('adds its row again as it stands, and reads why Strata cannot run a file', () => {
    const row = { key: 'q2-0-2', display_name: 'Q2_0', backend: 'strata', runtime_id: 'strata', artifact: 'C:/m/q.gguf', model_ref: null, context: 262144, fields: { args: ['--kv', 'int8'] } };
    const draft = finishDraft(row as unknown as Parameters<typeof finishDraft>[0]);
    expect(draft).toEqual({ ...row, fields: row.fields });
    expect(strataRefusalOf({ error_code: 'strata_cannot_run', reason: 'own_path', architecture: 'qwen35moe' })).toEqual({ reason: 'own_path', architecture: 'qwen35moe' });
    expect(strataRefusalOf({ error_code: 'strata_cannot_run', reason: 'architecture', architecture: '' })).toEqual({ reason: 'architecture', architecture: '?' });
    expect(strataRefusalOf({ error_code: 'strata_cannot_run', reason: 'other' })).toBeNull();
    expect(strataRefusalOf({ error_code: 'model_file_taken' })).toBeNull();
    for (const language of ['de', 'en'] as const) {
      const i18n = createI18n(language);
      expect(i18n.t('models.addSheet.strata.architecture', { architecture: 'qwen35' })).toContain('qwen35');
      expect(i18n.t('models.action.finishSetup')).not.toBe('models.action.finishSetup');
    }
  });

  // Found natively: a finish refused because another card holds the file said "the preparation did
  // not succeed, see the logs", while the pack had been written and the log ended in "OK".
  it('says why a finish failed instead of pointing at the logs whenever the job gave a reason', () => {
    expect(finishFailureOf({ error_code: 'model_file_taken', model: 'own-q2' }, 'C:/m/q.gguf is already the model `own-q2`')).toEqual({ kind: 'taken', holder: 'own-q2' });
    expect(finishFailureOf({ error_code: 'strata_cannot_run', reason: 'architecture', architecture: 'llama' }, 'x')).toEqual({ kind: 'strata', reason: 'architecture', architecture: 'llama' });
    expect(finishFailureOf({ error_code: 'other' }, 'the catalog changed')).toEqual({ kind: 'words', words: 'the catalog changed' });
    expect(finishFailureOf(null, ' ')).toEqual({ kind: 'logs' });
    for (const language of ['de', 'en'] as const) {
      const i18n = createI18n(language);
      expect(i18n.t('models.finish.taken', { holder: 'Own Q2' })).toContain('Own Q2');
      expect(i18n.t('models.finish.failedWords', { reason: 'the catalog changed' })).toContain('the catalog changed');
    }
  });
});
