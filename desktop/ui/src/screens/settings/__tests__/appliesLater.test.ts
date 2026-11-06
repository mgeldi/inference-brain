import { describe, expect, it } from 'vitest';

import { appliesLaterOnSave } from '../useAction';

// The badge rule of AA1: a row shows "Restart needed" / "At next model start" only for a change
// that awaits it. Which rows *can* await one is the static half of that rule, pinned here so the
// sections and the row agree on one answer.

describe('which settings can have a pending change (AA1)', () => {
  it('a row that applies at once never shows the badge', () => {
    expect(appliesLaterOnSave(false, undefined)).toBe(false);
    expect(appliesLaterOnSave(false, 'model-start')).toBe(true);
  });

  it('a restart row and a next-start row do, from the change on', () => {
    expect(appliesLaterOnSave(true, undefined)).toBe(true);
    expect(appliesLaterOnSave(false, 'model-start')).toBe(true);
  });
});
