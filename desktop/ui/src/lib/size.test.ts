import { describe, expect, it } from 'vitest';

import { createI18n } from '../i18n';
import { gbFromMib, gbText } from './size';

describe('a size in GB', () => {
  const en = createI18n('en');

  it('has a no-break space, one decimal, and no fraction for a whole number or from 100 GB up', () => {
    expect(gbFromMib(en, 32768)).toBe('32 GB');
    expect(gbFromMib(en, 28160)).toBe('27.5 GB');
    expect(gbText(en, 120.4)).toBe('120 GB');
    expect(gbText(createI18n('de'), 21.4)).toBe('21,4 GB');
  });

  it('reads MiB as the daemon counts them, 1024 to the GB', () => {
    expect(gbFromMib(en, 1536)).toBe(gbText(en, 1.5));
  });
});
