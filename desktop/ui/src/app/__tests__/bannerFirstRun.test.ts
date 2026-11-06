import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../api/fixtureData';
import { bannerOf } from '../liveState';

describe('the_banner_is_not_shown_on_a_first_run', () => {
  it('stays away while the catalog file is missing: no daemon runs yet, so none was lost', async () => {
    const { product } = await loadScenario('empty');

    expect(product.catalog_state.state).toBe('missing');
    expect(bannerOf('gone', product)).toBeNull();
    expect(bannerOf('lost', product)).toBeNull();
  });

  it('still says a daemon that should be there is not answering', async () => {
    const { product } = await loadScenario('daemon-gone');

    expect(product.catalog_state.state).toBe('present');
    expect(bannerOf('gone', product)).toBe('gone');
    expect(bannerOf('lost', product)).toBe('lost');
    expect(bannerOf('connected', product)).toBeNull();
  });

  it('keeps its old answer where the product is not known yet', () => {
    expect(bannerOf('gone')).toBe('gone');
    expect(bannerOf('gone', null)).toBe('gone');
  });
});
