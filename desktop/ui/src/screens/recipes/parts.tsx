// The lines every surface that shows recipe values shares, so that the three places (the tested
// suggestions of Models, the cards of the wizard, the recipe block of the model page) say the same
// thing in the same words: what the values are and where they were measured, that they were
// adjusted to this PC and how, and that they need a build the engine may not have.
import type { Recipe, RecipeFit } from '../../api/recipes';
import { useI18n } from '../../i18n/react';
import { cn } from '../../lib/cn';
import { MIDDLE_DOT, SPACE } from '../../lib/symbols';
import { adjustedWords, kindWords, needsWords, provenanceParts, wasAdjusted } from './words';

interface LineProps {
  readonly recipe: Recipe;
  readonly className?: string;
  readonly id?: string;
}

/**
 * "Measured, not guaranteed · date · hardware · engine and revision": the line that is always beside
 * a recipe's values. The method of the measurement is the line's tooltip.
 */
export function ProvenanceLine({ recipe, className, id }: LineProps) {
  const i18n = useI18n();
  const parts = provenanceParts(recipe, i18n);
  const method = recipe.provenance.method;
  return (
    <p id={id} data-slot="recipe-provenance" title={method === '' ? undefined : i18n.t('recipes.provenance.method', { method })} className={cn('m-0 text-xs leading-[18px] text-fg-3', className)}>
      <b className="font-medium text-fg-2">{kindWords(recipe, i18n)}</b>
      {parts.map((part) => (
        <span key={part}>
          {SPACE}
          {MIDDLE_DOT}
          {SPACE}
          {part}
        </span>
      ))}
    </p>
  );
}

interface NotesProps {
  readonly recipe: Recipe;
  readonly fit: RecipeFit | null;
  /** The memory of this PC's card, in MiB, when the page knows it. */
  readonly thisMib: number | null;
  /** Say it also when nothing was adjusted or the recipe could not be adjusted (the recipe block does). */
  readonly always?: boolean;
  readonly className?: string;
}

/** That the values were adjusted to this PC, from which card to which, and what changed. */
export function AdjustedLine({ recipe, fit, thisMib, always = false, className }: NotesProps) {
  const i18n = useI18n();
  if (!always && !wasAdjusted(recipe, fit)) return null;
  const sentences = adjustedWords(recipe, fit, thisMib, i18n);
  if (sentences === null) return null;
  const adjusted = wasAdjusted(recipe, fit);
  return (
    <p data-slot="recipe-adjusted" className={cn('m-0 text-xs leading-[18px] text-fg-3', className)}>
      {adjusted ? (
        <>
          <b className="font-medium text-fg-2">{sentences[0]}</b>
          {sentences.slice(1).map((sentence) => (
            <span key={sentence}>
              {SPACE}
              {sentence}
            </span>
          ))}
        </>
      ) : (
        sentences.join(SPACE)
      )}
    </p>
  );
}

/**
 * "Needs the turboquant build · Upstream fallback available": a build that is not the standard
 * engine. `compact` leaves out the first half, for a place whose verdict has just said it.
 */
export function NeedsLine({ recipe, compact = false, className }: { readonly recipe: Recipe; readonly compact?: boolean; readonly className?: string }) {
  const i18n = useI18n();
  const words = needsWords(recipe, i18n);
  if (words === null) return null;
  return (
    <p data-slot="recipe-needs" className={cn('m-0 text-xs leading-[18px] text-fg-3', className)}>
      {compact ? null : (
        <>
          <b className="font-medium text-fg-2">{words.title}</b>
          {SPACE}
          {MIDDLE_DOT}
          {SPACE}
        </>
      )}
      {words.fallback}
    </p>
  );
}

/** The three lines in their order, for a surface that has room for a few lines under a recipe's verdict. */
export function RecipeFacts({ recipe, fit, thisMib, className }: NotesProps) {
  return (
    <div className={cn('grid gap-0.5', className)}>
      <ProvenanceLine recipe={recipe} />
      <AdjustedLine recipe={recipe} fit={fit} thisMib={thisMib} />
      <NeedsLine recipe={recipe} compact />
    </div>
  );
}
