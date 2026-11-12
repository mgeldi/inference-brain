import { renderToStaticMarkup } from 'react-dom/server';
import { MemoryRouter } from 'react-router';
import { describe, expect, it } from 'vitest';

import { I18nProvider } from '../../../i18n/react';
import { RatesCard } from '../RatesCard';

// A Windows driver that does not know `total_energy_consumption` measures no answer: the card says
// why instead of waiting for an answer that cannot be measured.
describe('the average per model', () => {
  it('says the driver reports no counter, in both languages, and waits for answers otherwise', () => {
    const draw = (noCounter: boolean, language: 'en' | 'de') =>
      renderToStaticMarkup(
        <MemoryRouter>
          <I18nProvider language={language}>
            <RatesCard models={[]} noCounter={noCounter} />
          </I18nProvider>
        </MemoryRouter>,
      );
    expect(draw(true, 'en')).toContain('reports no energy counter');
    expect(draw(true, 'de')).toContain('meldet keinen Energiezähler');
    expect(draw(false, 'en')).toContain('No model has answered while being measured yet.');
  });
});
