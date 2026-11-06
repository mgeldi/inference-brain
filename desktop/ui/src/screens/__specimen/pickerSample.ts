// Sample rows for the model picker of the specimen: invented models (the repository rule: synthetic
// fixtures only), 48 of them, so that the list has to scroll. The first is loaded; some are not ready,
// each with the reason the picker gives in the language of the page. Names and numbers are data.
import type { PickerOption } from '../../components/domain/pickerList';
import { searchTextOf } from '../../components/domain/pickerList';
import type { I18n } from '../../i18n';

const QUANTS = ['Q4_K_M', 'Q5_K_M', 'Q8_0', 'IQ3_S'] as const;
const CONTEXTS = ['32K', '64K', '128K', '256K'] as const;
const ENGINES = ['llama.cpp', 'vLLM', 'PolyStrata'] as const;
const COUNT = 48;

export function sampleOptions(i18n: I18n): readonly PickerOption[] {
  return Array.from({ length: COUNT }, (_, index) => {
    const number = String(index + 1).padStart(2, '0');
    const name = `Sample model ${number}`;
    const facts = [QUANTS[index % QUANTS.length] ?? '', CONTEXTS[index % CONTEXTS.length] ?? '', ENGINES[index % ENGINES.length] ?? ''];
    const why =
      index === 0 ? null : index % 11 === 0 ? 'fit' : index % 7 === 0 ? 'engine' : index % 5 === 0 ? 'file' : null;
    const loaded = index === 0;
    return {
      key: `sample-${number}`,
      name,
      facts,
      glyph: loaded ? 'ready' : why === null ? 'stopped' : 'none',
      mark: loaded
        ? { text: i18n.t('modelPicker.loaded'), tone: 'good' }
        : why === null
          ? null
          : { text: i18n.t(`modelPicker.why.${why}`), tone: 'quiet' },
      ready: why === null,
      locked: false,
      running: loaded,
      search: searchTextOf([name, ...facts]),
    } satisfies PickerOption;
  });
}
