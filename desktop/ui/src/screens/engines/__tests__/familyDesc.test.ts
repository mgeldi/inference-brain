import { describe, expect, it } from 'vitest';

import { createI18n } from '../../../i18n';
import { familyDesc } from '../words';

describe('the_family_line_is_true_on_the_system_it_is_shown_on', () => {
  it('says FreeToken needs an NVIDIA card on Windows and works on the CPU elsewhere', () => {
    for (const lang of ['en', 'de'] as const) {
      const i18n = createI18n(lang);
      const windows = familyDesc(i18n, 'freetoken', 'windows');
      expect(windows).toContain('NVIDIA');
      expect(windows).not.toContain('CPU');
      expect(familyDesc(i18n, 'freetoken', 'linux')).toContain('CPU');
      expect(familyDesc(i18n, 'freetoken', 'other')).toBe(familyDesc(i18n, 'freetoken', 'linux'));
    }
  });

  it('keeps one line for the other engines on every system', () => {
    const i18n = createI18n('en');
    expect(familyDesc(i18n, 'vllm', 'windows')).toBe(familyDesc(i18n, 'vllm', 'linux'));
  });
});
