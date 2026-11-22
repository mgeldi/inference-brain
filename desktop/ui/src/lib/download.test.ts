import { expect, it } from 'vitest';

import { isLargeDownload } from './download';

it('shows the resume notice only for a large download', () => {
  expect(isLargeDownload(362_500_000)).toBe(false);
  expect(isLargeDownload(362_500_001)).toBe(true);
});
