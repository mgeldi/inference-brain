// A setup whose first start an app's request interrupted ended on "<other model> is
// running". The last step names the model it set up and says it was stopped.
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { ModelRow } from '../../../api';
import { createI18n } from '../../../i18n';
import { I18nProvider } from '../../../i18n/react';
import { displacedSetup } from '../displaced';
import type { StartPhase } from '../load';
import { StartLine } from '../LoadStep';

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

// Step 6 said "gpt-oss 20B is loaded" while the request of an app had Swift loaded in its place.
describe('the start line of step 6 when another model runs in its place', () => {
  const phase: StartPhase = { kind: 'start', state: 'done', loadedMib: null, expectedMib: null, failure: '' };
  const line = (other: string | null, language: 'en' | 'de'): string =>
    renderToStaticMarkup(
      <I18nProvider language={language}>
        <StartLine phase={phase} name="gpt-oss 20B" words="" other={other} onRetry={() => undefined} />
      </I18nProvider>,
    );

  it('says the set-up model was stopped again, not that it is loaded', () => {
    for (const language of ['en', 'de'] as const) {
      const i18n = createI18n(language);
      const page = line('Swift 1.5 IQ3_S', language);
      expect(page).toContain(i18n.t('wizard.done.displaced', { model: 'gpt-oss 20B', other: 'Swift 1.5 IQ3_S' }));
      expect(page).not.toContain(i18n.t('wizard.load.start.done', { model: 'gpt-oss 20B' }));
    }
  });

  it('says it is loaded when it is the one that runs', () => {
    expect(line(null, 'en')).toContain(createI18n('en').t('wizard.load.start.done', { model: 'gpt-oss 20B' }));
  });
});
