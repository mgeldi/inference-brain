// The words of a card of the model step: the verdict of a suggestion in this window's language, and
// the line that says where its numbers come from. Everything a person reads is a catalog key; the
// figures come from the recipe and the served rows.
import type { Recipe } from '../../api/recipes';
import type { Verdict } from '../models/words';
import type { I18n } from '../../i18n';
import { kText } from '../model-detail/words';
import { provenanceText } from '../recipes/words';
import { recipeVerdict } from './choices';
import type { RecipeFit } from '../../api/recipes';

/** The verdict of a suggestion that is not on this PC: what its fit says, in words. */
export function suggestionVerdict(recipe: Recipe, fit: RecipeFit | null, i18n: I18n): Verdict {
  const verdict = recipeVerdict(recipe, fit);
  switch (verdict.kind) {
    case 'fits':
      return { tone: verdict.tone, label: i18n.t('wizard.model.verdict.fits') };
    case 'lowered':
      return { tone: verdict.tone, label: i18n.t('wizard.model.verdict.lowered', { size: verdict.context === null ? '' : kText(i18n, verdict.context) }) };
    case 'system':
      return { tone: verdict.tone, label: i18n.t('wizard.model.verdict.system') };
    case 'needs-build':
      return { tone: verdict.tone, label: i18n.t('wizard.model.verdict.needsBuild', { build: recipe.requires[0]?.build ?? '' }) };
    case 'unknown':
      return { tone: verdict.tone, label: i18n.t('wizard.model.verdict.unknown') };
  }
}

/** "Measured, not guaranteed", then where and when: the words every surface that shows recipe values shares. */
export function provenanceLine(recipe: Recipe, i18n: I18n): string {
  return provenanceText(recipe, i18n);
}
