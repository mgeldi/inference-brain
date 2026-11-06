import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../api/fixtureData';
import { bannerOf } from '../liveState';

describe('the_wizard_says_a_daemon_that_died_and_not_one_that_was_never_started', () => {
  it('is quiet about a daemon that is not there while none has answered in this window', async () => {
    const { product } = await loadScenario('daemon-gone');

    expect(bannerOf('gone', product, { inWizard: true, heard: false })).toBeNull();
  });

  it('says a daemon that answered and then went, a crash while the model loads', async () => {
    const { product } = await loadScenario('daemon-gone');

    expect(bannerOf('gone', product, { inWizard: true, heard: true })).toBe('gone');
  });

  it('says a daemon that went quiet, heard or not, and everything outside the wizard as before', async () => {
    const { product } = await loadScenario('daemon-gone');

    expect(bannerOf('lost', product, { inWizard: true, heard: false })).toBe('lost');
    expect(bannerOf('gone', product, { inWizard: false, heard: false })).toBe('gone');
    expect(bannerOf('gone', product)).toBe('gone');
    expect(bannerOf('connected', product, { inWizard: true, heard: true })).toBeNull();
  });
});
