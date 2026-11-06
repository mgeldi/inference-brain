import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { createI18n } from '../../i18n';
import { I18nProvider } from '../../i18n/react';
import { FailedNote } from './Home';

// The start page says a model stopped unexpectedly and stayed stopped. The one place on the page
// that can ask why is that sentence, and only with a crash folder to read: a start that failed has
// no crash folder of its own, and a page whose shell cannot read one says nothing of it.

const noop = (): void => undefined;
const WORDS = 'The model stopped unexpectedly and stayed stopped. Details are in the logs.';

const draw = (onWhy: (() => void) | null, language: 'en' | 'de' = 'en'): string =>
  renderToStaticMarkup(
    <I18nProvider language={language}>
      <FailedNote words={WORDS} onWhy={onWhy} />
    </I18nProvider>,
  );

describe('the start page offers the reason beside the failed sentence', () => {
  it('says the sentence and offers the reason where there is a crash folder', () => {
    const html = draw(noop);

    expect(html).toContain(WORDS);
    expect(html).toContain(`>${createI18n('en').t('crash.why')}<`);
    expect(html).toContain('type="button"');
  });

  it('says the sentence alone where there is none', () => {
    const html = draw(null);

    expect(html).toContain(WORDS);
    expect(html).not.toContain('Why?');
  });

  it('asks in German', () => {
    const german = draw(noop, 'de');

    expect(german).toContain(`>${createI18n('de').t('crash.why')}<`);
    expect(german).toContain('>Warum?<');
  });
});
