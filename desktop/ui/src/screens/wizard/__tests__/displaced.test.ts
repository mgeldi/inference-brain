// WIN-221: a setup whose first start an app's request interrupted ended on "<other model> is
// running". The last step names the model it set up and says it was stopped.
import { describe, expect, it } from 'vitest';

import type { ModelRow } from '../../../api';
import { createI18n } from '../../../i18n';
import { displacedSetup } from '../displaced';

const rows = [{ key: 'ud-iq4', display_name: 'Qwen3.8 UD-IQ4_XS' }, { key: 'gpt-oss-20b', display_name: 'gpt-oss 20B' }] as unknown as readonly ModelRow[];

describe('the model the setup set up, when another runs in its place', () => {
  it('is named when another model runs', () => {
    expect(displacedSetup(rows, 'ud-iq4', 'gpt-oss-20b')).toBe('Qwen3.8 UD-IQ4_XS');
  });

  it('is nothing to say when it runs, nothing runs, or the setup names none', () => {
    expect(displacedSetup(rows, 'ud-iq4', 'ud-iq4')).toBeNull();
    expect(displacedSetup(rows, 'ud-iq4', null)).toBeNull();
    expect(displacedSetup(rows, null, 'gpt-oss-20b')).toBeNull();
  });

  it('says both models in both languages', () => {
    for (const i18n of [createI18n('en'), createI18n('de')]) {
      const text = i18n.t('wizard.done.displaced', { model: 'Qwen3.8 UD-IQ4_XS', other: 'gpt-oss 20B' });
      expect(text).toContain('Qwen3.8 UD-IQ4_XS');
      expect(text).toContain('gpt-oss 20B');
    }
  });
});
