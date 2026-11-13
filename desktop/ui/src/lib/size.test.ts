import { describe, expect, it } from 'vitest';

import { createI18n } from '../i18n';
import { gbFromMib, gbText, tenthsOf } from './size';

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

describe('parts that add up to the head (WIN-290)', () => {
  it('rounds the parts together, so the legend adds up to the rounded sum', () => {
    // Home: used 30 935 MiB read "30,2", the model 28 422 and the rest 2 513 "27,8 + 2,5".
    const [model = 0, other = 0] = tenthsOf([28_422, 2_513]);
    expect(Math.round((model + other) * 10)).toBe(Math.round((30_935 / 1024) * 10));
    expect([model, other]).toEqual([27.8, 2.4]);
  });

  it('leaves parts that already add up as they round each on their own', () => {
    expect(tenthsOf([1024, 2048])).toEqual([1, 2]);
    expect(tenthsOf([])).toEqual([]);
    expect(tenthsOf([-5, 1536])).toEqual([0, 1.5]);
  });
});
