// The head's start action (F5), as data: which of the three words the button says, and whether it can
// be pressed. The page's head offers the start of the start page and the Models list — the same call
// through the memory check — so the same rules hold: no button for the model that runs (its state line
// says it runs), "Switch to this model" when another runs, "Start" when nothing runs, and "Save and
// start" while the page has staged edits, because the start would run the settings that are not saved
// yet. While one of those is in flight the button is busy, in the start page's word.
import type { ButtonVariant } from '../../components/ui/Button';
import type { MessageKey } from '../../i18n';

/** The start's fill: a screen has one primary, and the bar's apply is the other candidate (see `headStartOf`). */
type Variant = Extract<ButtonVariant, 'primary' | 'secondary'>;

/** The three words of the button, and the in-flight word of the start page. */
const LABEL: Readonly<Record<'start' | 'switch' | 'save-and-start' | 'busy', MessageKey>> = {
  start: 'modelDetail.head.start',
  switch: 'modelDetail.head.switchTo',
  'save-and-start': 'modelDetail.head.saveAndStart',
  busy: 'home.head.starting',
};

export interface HeadStartInput {
  /** This model runs. */
  readonly thisRuns: boolean;
  /** A model that is not this one runs (the state of the Models list: ready, loading, restoring, sleeping). */
  readonly otherRuns: boolean;
  /** The page has staged edits that apply would save. */
  readonly dirty: boolean;
  /** A start, a switch, or the save that comes first, has been sent and has not ended. */
  readonly pending: boolean;
  /** The bar would save if it were asked: an open entry, a refusal or a preview in flight holds it back. */
  readonly canApply: boolean;
  /**
   * The row is archived: its model's data is gone, and every door that starts a model refuses it with
   * `model_archived` (`config::archive`), so the head offers no start. Optional: a caller that says
   * nothing keeps the words it always had.
   */
  readonly archived?: boolean;
  /**
   * The model file is not on this PC, or is no whole model (WIN-213, WIN-210): the service refuses
   * the start before anything is stopped, so the head offers none. Optional, like `archived`.
   */
  readonly unusableFile?: boolean;
}

export type HeadStart =
  /** Nothing to press here. */
  | { readonly kind: 'none' }
  /** In flight: the button stays where it is, busy, with the start page's word. */
  | { readonly kind: 'busy'; readonly label: MessageKey; readonly variant: Variant }
  /** Ready to press, with the word of what it does. */
  | { readonly kind: 'start' | 'switch' | 'save-and-start'; readonly label: MessageKey; readonly enabled: boolean; readonly variant: Variant };

/**
 * What the head's start button is, from where the page stands. The strongest button of a screen is
 * its one primary: with nothing staged the bar's apply is off, so the start is the page's primary
 * action; with a staged page the bar's apply is the page's primary, and the head's start is quiet.
 */
export function headStartOf({ thisRuns, otherRuns, dirty, pending, canApply, archived = false, unusableFile = false }: HeadStartInput): HeadStart {
  const variant: Variant = dirty ? 'secondary' : 'primary';
  // An archived card starts nothing: the daemon refuses it, so the page offers no button for it.
  if (thisRuns || archived || unusableFile) return { kind: 'none' };
  if (pending) return { kind: 'busy', label: LABEL.busy, variant };
  if (dirty) return { kind: 'save-and-start', label: LABEL['save-and-start'], enabled: canApply, variant };
  return otherRuns
    ? { kind: 'switch', label: LABEL.switch, enabled: true, variant }
    : { kind: 'start', label: LABEL.start, enabled: true, variant };
}

/**
 * "Save and start": the save of the bar first — the same `detail.save()` the bar's button calls, the
 * one-time arguments question included — and the start only when the save went through. A save that
 * was refused leaves the model as it was.
 */
export async function saveThenStart(save: () => Promise<boolean>, start: () => Promise<unknown>): Promise<boolean> {
  if (!(await save())) return false;
  await start();
  return true;
}
