import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../../api/fixtureData';
import { liveStateOf } from '../../../app/liveState';
import { buildItems, type ModelItem } from '../items';
import { plainNameOf } from '../words';

// `windows` serves the row the window registers for a file the person chose: named after its file
// (`Qwen3.5-2B-Q4_K_M`), no repository. The installed app's simple card showed that file name cut off;
// it shows the name without the quant the simple card leaves out.

/** The separator of a Windows path, which the installed daemon serves in `file`. */
const BACKSLASH = String.fromCharCode(92);

async function windowsItems(): Promise<readonly ModelItem[]> {
  const loaded = await loadScenario('windows');
  if (loaded.dashboard === null) throw new Error('the windows scenario has a dashboard');
  const live = liveStateOf({ connection: loaded.connection, dashboard: loaded.dashboard, product: loaded.product });
  return buildItems({ dashboard: loaded.dashboard, product: loaded.product, live });
}

describe('the name a simple card shows', () => {
  it('leaves the quant out of a name that is only the file’s, and keeps every other name', async () => {
    const items = await windowsItems();
    const by = Object.fromEntries(items.map((item) => [item.key, plainNameOf(item)]));
    expect(by).toEqual({ 'strata-swift-1-5-iq3-s': 'Swift 1.5 IQ3_S', 'qwen3-5-2b-q4-k-m': 'Qwen3.5-2B' });
  });

  it('keeps a name a person typed even when it ends like a quant, and a file of another name', async () => {
    const [, registered] = await windowsItems();
    if (registered === undefined) throw new Error('the registered row');
    const typed = { ...registered, name: 'Mine Q4_K_M', row: { ...registered.row, display_name: 'Mine Q4_K_M' } };
    expect(plainNameOf(typed)).toBe('Mine Q4_K_M');
    const windowsPath = { ...registered, row: { ...registered.row, file: ['C:', 'models', 'unsloth', 'Qwen3.5-2B-GGUF', 'Qwen3.5-2B-Q4_K_M.gguf'].join(BACKSLASH) } };
    expect(plainNameOf(windowsPath)).toBe('Qwen3.5-2B');
    const unnamedQuant = { ...registered, row: { ...registered.row, quant: 'unspecified' } };
    expect(plainNameOf(unnamedQuant)).toBe('Qwen3.5-2B-Q4_K_M');
  });
});
