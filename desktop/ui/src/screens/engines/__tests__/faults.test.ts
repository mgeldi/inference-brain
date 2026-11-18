import { describe, expect, it } from 'vitest';

import type { JobSnapshot } from '../../../api';
import { createI18n, de, en } from '../../../i18n';
import { faultOf } from '../faults';
import { noteWords } from '../words';

const job = (status: JobSnapshot['status'], result: JobSnapshot['result']): JobSnapshot => ({
  id: 'j',
  label: 'Install FreeToken 0.1.3 (isolated Python environment)',
  stage: 'complete',
  status,
  progress: null,
  downloaded_bytes: 0,
  total_bytes: null,
  message: '',
  log_path: '',
  error: 'Installing the packages failed: this version was not found in the package index',
  result,
  setup: null,
});

describe('the cause of a failed install', () => {
  it('is read from the error_code the failed job carries', () => {
    const fault = faultOf(job('failed', { error_code: 'package_not_found' }));
    expect(fault?.code).toBe('package_not_found');
    expect(fault?.key).toBe('engines.fault.package_not_found');
  });

  it('distinguishes a Basalt GPU mismatch from missing hardware information and an old driver', () => {
    for (const code of ['basalt_gpu_incompatible', 'basalt_gpu_unknown', 'basalt_driver_old']) {
      const fault = faultOf(job('failed', { error_code: code, found: '576.80', wanted: '580.0' }));
      expect(fault?.key).toBe(`engines.fault.${code}`);
      if (fault === null) throw new Error(code);
      for (const language of ['de', 'en'] as const) {
        const text = createI18n(language).dynamic(fault.key, fault.values);
        if (code === 'basalt_driver_old') {
          expect(text).toContain('576.80');
          expect(text).toContain('580.0');
        }
        if (code === 'basalt_gpu_incompatible') expect(text).toContain('12.0');
      }
    }
  });

  it('keeps the Python it found and the range the engine needs for the words that name them', () => {
    const fault = faultOf(job('failed', { error_code: 'python_unsupported', found: '3.14', wanted: '3.10 to 3.13' }));
    expect(fault?.values).toEqual({ found: '3.14', wanted: '3.10 to 3.13' });
    const i18n = createI18n('de');
    expect(i18n.dynamic(fault?.key ?? 'engines.fault.installer_failed', fault?.values)).toBe('Python 3.14 kann die Engine nicht ausführen; nötig ist Python 3.10 to 3.13. Eines installieren und es erneut versuchen.');
  });

  it('keeps the driver Strata found and the one it needs, in both languages', () => {
    const fault = faultOf(job('failed', { error_code: 'strata_driver_old', found: '570.86', wanted: '575.51' }));
    expect(fault?.key).toBe('engines.fault.strata_driver_old');
    expect(fault?.values).toEqual({ found: '570.86', wanted: '575.51' });
    const key = fault?.key ?? 'engines.fault.installer_failed';
    expect(createI18n('en').dynamic(key, fault?.values)).toBe('The NVIDIA driver 570.86 is too old for Strata. It needs 575.51 or newer. Update the driver and try again.');
    expect(createI18n('de').dynamic(key, fault?.values)).toBe('Der NVIDIA-Treiber 570.86 ist zu alt für Strata; nötig ist 575.51 oder neuer. Den Treiber aktualisieren und es erneut versuchen.');
  });

  it('words a reinstall that met a running model or a kept folder without the path (WIN-258)', () => {
    const running = faultOf(job('failed', { error_code: 'runtime_running' }));
    expect(createI18n('de').dynamic(running?.key ?? 'engines.fault.installer_failed', running?.values)).toBe(
      'Gerade läuft ein Modell mit dieser Engine. Das Modell stoppen und dann erneut installieren.',
    );
    const unknown = faultOf(job('failed', { error_code: 'runtime_state_unknown' }));
    expect(unknown?.key).toBe('engines.fault.runtime_state_unknown');
    expect(createI18n('de').dynamic(unknown?.key ?? 'engines.fault.installer_failed', unknown?.values)).toContain('Hintergrunddienst');
    const kept = faultOf(job('failed', { error_code: 'version_folder_kept' }));
    expect(kept?.key).toBe('engines.fault.version_folder_kept');
    expect(createI18n('en').dynamic(kept?.key ?? 'engines.fault.installer_failed', kept?.values)).not.toMatch(/[\\/]/);
  });

  it('is nothing for a job that succeeded, has no result, or names a cause this build has no words for', () => {
    expect(faultOf(null)).toBeNull();
    expect(faultOf(job('succeeded', { error_code: 'disk_full' }))).toBeNull();
    expect(faultOf(job('failed', null))).toBeNull();
    expect(faultOf(job('failed', { error: 'x' }))).toBeNull();
    expect(faultOf(job('failed', { error_code: 'a_cause_from_a_newer_product' }))).toBeNull();
    expect(faultOf(job('failed', { error_code: 'toString' }))).toBeNull();
    expect(faultOf(job('failed', { error_code: 'preflight_blocked', preflight_facts: {} }))).toBeNull();
  });
});

describe('the sentences the product writes about an engine', () => {
  const english = createI18n('en');
  const german = createI18n('de');

  it('carry the range of Python in the German words too, and leave a sentence it does not know as it was written', () => {
    expect(noteWords(german, 'Python 3.10 to 3.13 must be installed on this PC.')).toBe('Auf diesem PC muss Python 3.10 bis 3.13 installiert sein.');
    expect(noteWords(english, 'Python 3.10 to 3.13 must be installed on this PC.')).toBe('Python 3.10 to 3.13 must be installed on this PC.');
    expect(noteWords(german, 'A sentence from a newer product.')).toBe('A sentence from a newer product.');
  });

  it('say nothing a developer would write', () => {
    for (const catalog of [en, de]) {
      for (const sentence of Object.values(catalog.engines.note)) {
        expect(sentence).not.toMatch(/qualif|withheld|upstream|recipe|couples|CUDA dependencies|Qualifizierung|zurückgehalten/i);
      }
    }
  });
});
