// The rows and the words a model picker is given, read from the store the shell feeds: the same
// catalog rows, verdicts and live state the Models screen draws, made into the picker's rows. Every
// screen that picks a model calls this and hands the result to `<ModelPicker>`.
import { useMemo } from 'react';

import type { ModelPickerWords } from '../../components/domain/ModelPicker';
import type { PickerOption } from '../../components/domain/pickerList';
import { useAppState, useLive } from '../../app/AppContext';
import { useI18n } from '../../i18n/react';
import { buildItems } from './items';
import { useServedModels } from './useServedModels';
import { optionsOf, pickerWords, type Purpose } from './pick';

export interface PickerModels {
  readonly options: readonly PickerOption[];
  readonly words: ModelPickerWords;
  /** The daemon has answered with a catalog; before that the picker has nothing to list. */
  readonly loaded: boolean;
}

/** The picker's rows for the catalog the daemon serves, for what the picker is for, and the picker's words. */
export function usePickerModels(purpose: Purpose): PickerModels {
  const i18n = useI18n();
  const served = useServedModels();
  const product = useAppState((state) => state.product);
  const live = useLive();
  const options = useMemo(
    () => (served === null ? [] : optionsOf(buildItems({ dashboard: served, product, live }), i18n, purpose)),
    [served, product, live, i18n, purpose],
  );
  const words = useMemo(() => pickerWords(i18n), [i18n]);
  return { options, words, loaded: served !== null };
}
