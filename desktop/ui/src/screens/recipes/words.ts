// The words of a recipe: where its values come from, what the fit adjusted, which build it needs, and
// each setting and value as a person reads them. Everything a person reads is a catalog key; the
// figures come from the recipe and the fit the library answered. Pure, so a test reads both languages.
import type { Recipe, RecipeFit, RecipeProvenance } from '../../api/recipes';
import type { I18n } from '../../i18n';
import { MIDDLE_DOT, SPACE } from '../../lib/symbols';
import { kText } from '../model-detail/words';
import { gbText, bytesText } from '../models/words';
import { loweredOf, needOf, valuesOf, type Value } from './values';

const MIB_PER_GIB = 1024;

/** "Measured, not guaranteed", or that it is an example: what the values are. */
export function kindWords(recipe: Recipe, i18n: I18n): string {
  return i18n.t(recipe.status === 'measured' ? 'recipes.kind.measured' : 'recipes.kind.example');
}

/**
 * The machine a recipe was measured on, in the window's language. A recipe that states it as numbers (how
 * many cards, their memory, and the system memory) is worded here, so a German window does not show an
 * English sentence; one that states only the text shows the text, which is the data's own words. A
 * measured speed of a recommended pair (`pairWords.ts`) is worded the same way: it takes the same four figures.
 */
export function hardwareWords(recipe: { readonly provenance: Pick<RecipeProvenance, 'gpu_count' | 'vram_mib' | 'ram_mib' | 'hardware'> }, i18n: I18n): string {
  const { gpu_count: cards, vram_mib: card, ram_mib: system, hardware } = recipe.provenance;
  if (cards === null || card === null) return hardware;
  const gpus = i18n.tn('recipes.hardware.cards', cards, { memory: gbText(i18n, card / MIB_PER_GIB) });
  return system === null ? gpus : i18n.t('recipes.hardware.withMemory', { cards: gpus, ram: gbText(i18n, system / MIB_PER_GIB) });
}

/** Date, hardware, engine and revision: the parts of where a measurement was made, those the recipe states. */
export function provenanceParts(recipe: Recipe, i18n: I18n): readonly string[] {
  const { measured_on: date, backend_revision: engine } = recipe.provenance;
  return [date, hardwareWords(recipe, i18n), engine].filter((part) => part.trim() !== '');
}

/** What the values are, then where and when they were measured: the one line beside every recipe value. */
export function provenanceText(recipe: Recipe, i18n: I18n): string {
  const parts = provenanceParts(recipe, i18n);
  return [kindWords(recipe, i18n), ...parts].join(`${SPACE}${MIDDLE_DOT}${SPACE}`);
}

/** The summary in the window's language: German where the data has one, the data's own words otherwise. */
export function summaryOf(recipe: Recipe, i18n: I18n): string {
  return i18n.language === 'de' && recipe.summary_de !== '' ? recipe.summary_de : recipe.summary;
}

/** The size of the recipe's file, or `null` where the recipe does not say (never estimated from the quant). */
export function sizeWords(recipe: Recipe, i18n: I18n): string | null {
  return recipe.size_bytes === null ? null : bytesText(recipe.size_bytes, i18n);
}

/** A setting's name. */
export function settingName(key: string, i18n: I18n): string {
  switch (key) {
    case 'context':
    case 'gpu_layers':
    case 'parallel':
    case 'batch':
    case 'threads':
    case 'kv_cache':
    case 'reasoning_budget':
    case 'temperature':
    case 'top_p':
    case 'top_k':
    case 'min_p':
      return i18n.t(`recipes.setting.${key}`);
    default:
      return i18n.t('recipes.setting.other', { key });
  }
}

/** A value as a person reads it: the memory as a K figure, the placement in words, the rest as written. */
export function valueWords(key: string, value: string, i18n: I18n): string {
  const count = Number(value);
  if (key === 'context' && Number.isFinite(count)) return kText(i18n, count);
  if (key === 'gpu_layers') {
    if (value === 'all' || value === 'auto') return i18n.t(`recipes.value.${value}`);
    if (Number.isInteger(count)) return i18n.tn('recipes.value.layers', count);
  }
  return value;
}

/** The measured card and this PC's, in words, when the recipe states the first and the machine the second. */
function cardWords(recipe: Recipe, thisMib: number | null, i18n: I18n): string {
  const measured = recipe.provenance.vram_mib;
  // A card as large as the measured one (or larger) is not why a value was lowered: say nothing of it.
  if (measured === null || (thisMib !== null && thisMib >= measured)) return '';
  const there = gbText(i18n, measured / MIB_PER_GIB);
  return thisMib === null
    ? i18n.t('recipes.adjusted.onMeasured', { measured: there })
    : i18n.t('recipes.adjusted.onCards', { measured: there, here: gbText(i18n, thisMib / MIB_PER_GIB) });
}

/** One lowered value as a short phrase: "memory 128K → 64K". */
export function loweringWords(value: Value, i18n: I18n): string {
  const was = value.was ?? '';
  const from = valueWords(value.key, was, i18n);
  const to = valueWords(value.key, value.value, i18n);
  switch (value.key) {
    case 'context':
      return i18n.t('recipes.adjusted.memory', { from, to });
    case 'parallel':
      return i18n.t('recipes.adjusted.parallel', { from, to });
    case 'gpu_layers':
      return i18n.t('recipes.adjusted.system');
    default:
      return i18n.t('recipes.adjusted.other', { setting: settingName(value.key, i18n).toLowerCase(), from, to });
  }
}

/**
 * Whether and how the recipe was adjusted to this PC, in sentences: that it was, from which card to
 * which, and what changed. `null` for a recipe with no fit to speak of (none asked for).
 */
export function adjustedWords(recipe: Recipe, fit: RecipeFit | null, thisMib: number | null, i18n: I18n): readonly string[] | null {
  if (fit === null) return null;
  if (!fit.fitted) return [i18n.t('recipes.adjusted.unknown')];
  const lowered = loweredOf(valuesOf(recipe, fit, false));
  if (lowered.length === 0) return [i18n.t('recipes.adjusted.nothing')];
  const card = cardWords(recipe, thisMib, i18n);
  return [
    i18n.t('recipes.adjusted.lead'),
    ...(card === '' ? [] : [card]),
    i18n.t('recipes.adjusted.changes', { changes: lowered.map((value) => loweringWords(value, i18n)).join(', ') }),
  ];
}

/** Whether the fit changed anything: the recipe says so wherever it shows its values. */
export function wasAdjusted(recipe: Recipe, fit: RecipeFit | null): boolean {
  return fit?.fitted === true && loweredOf(valuesOf(recipe, fit, false)).length > 0;
}

/** "Needs the turboquant build", and whether the library gives values for the standard one. */
export function needsWords(recipe: Recipe, i18n: I18n): { readonly title: string; readonly fallback: string; readonly reason: string } | null {
  const need = needOf(recipe);
  if (need === null) return null;
  return {
    title: i18n.t('recipes.needs.build', { build: need.build }),
    fallback: i18n.t(need.fallback ? 'recipes.needs.fallback' : 'recipes.needs.noFallback'),
    reason: recipe.requires[0]?.reason ?? '',
  };
}
