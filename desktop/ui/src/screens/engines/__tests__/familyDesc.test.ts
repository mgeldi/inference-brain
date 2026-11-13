import { describe, expect, it } from 'vitest';

import { createI18n } from '../../../i18n';
import { familyDesc } from '../words';

describe('the_family_line_is_true_on_the_system_it_is_shown_on', () => {
  it('says FreeToken needs an NVIDIA card: its install brings CUDA 13 wheels on Linux and on Windows', () => {
    for (const lang of ['en', 'de'] as const) {
      const line = familyDesc(createI18n(lang), 'freetoken');
      expect(line).toContain('NVIDIA');
      expect(line).not.toContain('CPU');
    }
  });
});
