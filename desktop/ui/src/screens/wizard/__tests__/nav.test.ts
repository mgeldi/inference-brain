import { describe, expect, it } from 'vitest';

import { RECOMMENDATION_ASK, wizardAskOf } from '../nav';

// Another screen opens the wizard on its recommendation with a location state: a pair chosen
// ("Suitable for this PC") or none ("Recommended for this PC", the palette; WIN-170).
describe('the ask of a location state', () => {
  it('opens the recommendation with a pair, or with the library’s own first choice', () => {
    expect(wizardAskOf({ step: 'recommend', pair: 'gpt-oss-20b' })).toEqual({ step: 'recommend', pair: 'gpt-oss-20b' });
    expect(wizardAskOf(RECOMMENDATION_ASK)).toEqual({ step: 'recommend', pair: null });
    expect(wizardAskOf({ step: 'recommend' })).toEqual(RECOMMENDATION_ASK);
  });

  it('is no ask for another step, an empty pair or no state', () => {
    expect(wizardAskOf({ step: 'done', pair: 'x' })).toBeNull();
    expect(wizardAskOf({ step: 'recommend', pair: '' })).toBeNull();
    expect(wizardAskOf(null)).toBeNull();
    expect(wizardAskOf('recommend')).toBeNull();
  });
});
