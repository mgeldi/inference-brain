import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../api/fixtureData';
import { bannerOf } from '../liveState';

describe('a_daemon_the_person_stopped_is_not_called_a_fault', () => {
  it('shows no "does not answer" strip for a daemon stopped from this window', async () => {
    const { product } = await loadScenario('daemon-gone');

    expect(bannerOf('gone', product, { inWizard: false, heard: true, stoppedByUser: true })).toBeNull();
  });

  it('still says a daemon that went quiet, stopped on purpose or not', async () => {
    const { product } = await loadScenario('daemon-gone');

    expect(bannerOf('lost', product, { inWizard: false, heard: true, stoppedByUser: true })).toBe('lost');
  });

  it('says a daemon that went without being asked to', async () => {
    const { product } = await loadScenario('daemon-gone');

    expect(bannerOf('gone', product, { inWizard: false, heard: true, stoppedByUser: false })).toBe('gone');
  });
});
