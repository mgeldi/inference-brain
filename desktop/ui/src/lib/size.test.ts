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

  it('keeps the first part, the model, at its own rounding, the figure said of it in words (WIN-302)', () => {
    // 27.945 GB of model beside 1.83 GB of other programs: the largest remainder gave the model the
    // tenth (28.0) while the line said 27.9. The model keeps 27.9, the other programs take the tenth.
    const model = 27.945 * 1024;
    expect(gbFromMib(createI18n('en'), model)).toBe(gbText(createI18n('en'), 27.9));
    expect(tenthsOf([model, 1.83 * 1024])).toEqual([27.9, 1.9]);
    // WIN-301: the need of 46.84 GB is 46.8 in the line and in the legend, the rest takes the tenth.
    const [need = 0, rest = 0] = tenthsOf([46.84 * 1024, 16.52 * 1024]);
    expect([need, rest]).toEqual([46.8, 16.6]);
    // The first part rounded up leaves the others the tenths that are left of the sum.
    expect(tenthsOf([0.06 * 1024, 0.04 * 1024, 0.04 * 1024])).toEqual([0.1, 0, 0]);
  });

  it('leaves parts that already add up as they round each on their own', () => {
    expect(tenthsOf([1024, 2048])).toEqual([1, 2]);
    expect(tenthsOf([])).toEqual([]);
    expect(tenthsOf([-5, 1536])).toEqual([0, 1.5]);
  });
});
