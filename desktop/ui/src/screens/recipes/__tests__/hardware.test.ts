import { describe, expect, it } from 'vitest';

import { FIXTURE_RECIPES } from '../../../api/fixtureRecipes';
import { RecipeSchema, type Recipe } from '../../../api/recipes';
import { createI18n } from '../../../i18n';
import { hardwareWords, sizeWords, summaryOf } from '../words';

// T-09Q: the library now says a recipe's machine as numbers (cards, their memory, the system memory),
// its file's size and its summary in German, and the window words them per language. A recipe that
// states none of it still reads: the data's own text, and a size that is unknown.

const en = createI18n('en');
const de = createI18n('de');

function first(): Recipe {
  const found = FIXTURE_RECIPES[0];
  if (found === undefined) throw new Error('the fixture has recipes');
  return found;
}

/** A recipe as the library answers it, with the provenance numbers the case states. */
function stating(provenance: Record<string, unknown>): Recipe {
  const base = first();
  return RecipeSchema.parse({ ...base, provenance: { ...base.provenance, gpu_count: null, ram_mib: null, ...provenance } });
}

describe('the machine a recipe was measured on', () => {
  it('is worded in the window’s language from the numbers', () => {
    const recipe = stating({ gpu_count: 1, vram_mib: 32768, ram_mib: 65536 });
    expect(hardwareWords(recipe, en).replaceAll(' ', ' ')).toBe('one 32 GB graphics card and 64 GB of system memory');
    expect(hardwareWords(recipe, de).replaceAll(' ', ' ')).toBe('eine Grafikkarte mit 32 GB und 64 GB Arbeitsspeicher');
  });

  it('counts several cards, each with its memory', () => {
    const recipe = stating({ gpu_count: 2, vram_mib: 24576, ram_mib: 131072 });
    expect(hardwareWords(recipe, en).replaceAll(' ', ' ')).toBe('2 graphics cards with 24 GB each and 128 GB of system memory');
    expect(hardwareWords(recipe, de).replaceAll(' ', ' ')).toBe('2 Grafikkarten mit je 24 GB und 128 GB Arbeitsspeicher');
  });

  it('leaves the system memory out when the recipe does not state it', () => {
    const recipe = stating({ gpu_count: 1, vram_mib: 32768, ram_mib: null });
    expect(hardwareWords(recipe, en).replaceAll(' ', ' ')).toBe('one 32 GB graphics card');
  });

  it('is the data’s own text when the numbers are not all there', () => {
    const noCount = stating({ gpu_count: null, vram_mib: 32768 });
    const noCard = stating({ gpu_count: 1, vram_mib: null });
    expect(hardwareWords(noCount, de)).toBe(noCount.provenance.hardware);
    expect(hardwareWords(noCard, en)).toBe(noCard.provenance.hardware);
  });
});

describe('what the library now says about a recipe’s file and summary', () => {
  it('shows the German summary where the data has one and the English one where it has not', () => {
    const recipe = first();
    expect(summaryOf(recipe, de)).toBe(recipe.summary_de);
    expect(summaryOf({ ...recipe, summary_de: '' }, de)).toBe(recipe.summary);
    expect(summaryOf(recipe, en)).toBe(recipe.summary);
  });

  it('shows the size from the recipe and nothing for a recipe that states none', () => {
    const recipe = first();
    expect(sizeWords(recipe, en)).not.toBeNull();
    expect(sizeWords({ ...recipe, size_bytes: null }, en)).toBeNull();
  });

  it('reads a recipe the library answers with the new keys, and one from before them', () => {
    const wire = { ...first(), size_bytes: 5027782752, summary_de: 'Ein Beispiel.' };
    expect(RecipeSchema.parse(wire)).toMatchObject({ size_bytes: 5027782752, summary_de: 'Ein Beispiel.' });
    const without = (source: Record<string, unknown>, keys: readonly string[]): Record<string, unknown> =>
      Object.fromEntries(Object.entries(source).filter(([key]) => !keys.includes(key)));
    const older = without(wire, ['size_bytes', 'summary_de']);
    const parsed = RecipeSchema.parse({ ...older, provenance: without(wire.provenance, ['gpu_count', 'ram_mib']) });
    expect(parsed.size_bytes).toBeNull();
    expect(parsed.summary_de).toBe('');
    expect(parsed.provenance.gpu_count).toBeNull();
    expect(parsed.provenance.ram_mib).toBeNull();
  });
});
