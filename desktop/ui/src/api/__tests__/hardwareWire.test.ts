import { describe, expect, it } from 'vitest';

import { loadScenario } from '../fixtureData';
import { ProductSnapshotSchema } from '../schemas';

/** The hardware inventory of the product snapshot: the card's compute capability is a string the library
 *  reads from `nvidia-smi`, and a card that does not state it (an older driver, a build before the field)
 *  reads as `null`, never as a guess. */
describe('the compute capability of a card', () => {
  it('reads from the scenario as the text the library writes', async () => {
    const ready = await loadScenario('ready');
    expect(ready.product.hardware.gpu[0]?.compute_cap).toBe('12.0');
  });

  it('reads as null when the key is absent or null', async () => {
    const ready = await loadScenario('ready');
    const base = { name: 'Example GPU', memory_mib: 8192, driver: '470.1' };
    const read = (gpu: object) =>
      ProductSnapshotSchema.parse({
        ...ready.product,
        hardware: { ...ready.product.hardware, gpu: [gpu] },
      }).hardware.gpu[0]?.compute_cap;
    expect(read(base)).toBeNull();
    expect(read({ ...base, compute_cap: null })).toBeNull();
    expect(read({ ...base, compute_cap: '12.0' })).toBe('12.0');
  });
});
