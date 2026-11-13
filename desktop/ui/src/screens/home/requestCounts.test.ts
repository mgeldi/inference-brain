import { describe, expect, it } from 'vitest';

import { de } from '../../i18n/de';
import { en } from '../../i18n/en';

// WIN-185: Start showed "Requests · 1 h 6" in the strip and "Requests 1" in the speed card. They are two
// counts (every request the port accepted in the hour; the requests of the chosen range whose speed the
// engine reported), so they carry two names, and the speed card's tip names the strip's figure.
describe('the two request counts of Start', () => {
  it('have different names, and the speed card says which the other one is', () => {
    for (const words of [en, de]) {
      expect(words.home.speed.requests).not.toBe(words.home.gap.lastHour);
      expect(words.home.speed.requestsTip).toContain(words.home.gap.lastHour);
    }
  });
});
