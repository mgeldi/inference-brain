// The words of the modal that are put together from numbers and states: what it says of the
// measured situation, and why a way out is not offered. Every sentence comes from the catalog
// (`i18n/preflightEn.ts`); the screen holds none, and a test reads the English and the German of a
// state without drawing it.
import type { I18n } from '../../i18n';
import type { PreflightFacts } from '../../api/preflight';
import { liftSentence } from '../model-detail/liftWords';
import { situationOf } from './situation';
import type { WhyNot } from './ways';
import { gbFromMib } from '../../lib/size';

/** The sentence under the title: what the memory check measured, in the figures the reply carries. */
export function bodyOf(i18n: I18n, facts: PreflightFacts, model: string): string {
  const { t } = i18n;
  const s = situationOf(facts);
  if (s.beyondMachine && s.needMib !== null && s.cardMib !== null && s.machineMib !== null) {
    const ram = s.machineMib - s.cardMib;
    return t('preflight.body.machine', {
      model,
      need: gbFromMib(i18n, s.needMib),
      card: gbFromMib(i18n, s.cardMib),
      ram: gbFromMib(i18n, ram),
      total: gbFromMib(i18n, s.machineMib),
    });
  }
  if (s.needMib === null) return t('preflight.body.nothing', { model });
  const need = gbFromMib(i18n, s.needMib);
  if (s.freeMib === null) return t('preflight.body.unknownFree', { model, need });
  const free = gbFromMib(i18n, s.freeMib);
  return t(facts.estimate_mib === null ? 'preflight.body.weights' : 'preflight.body.estimate', { model, need, free });
}

/** The title: the machine as a whole is too small, or only what is free now. */
export function titleOf(i18n: I18n, facts: PreflightFacts, model: string): string {
  return i18n.t(situationOf(facts).beyondMachine ? 'preflight.title.machine' : 'preflight.title.now', { model });
}

/** Why a way out is not offered, in words. */
export function whyWords(i18n: I18n, why: WhyNot, way: 'less' | 'system' | 'hook'): string {
  const { t } = i18n;
  switch (why.kind) {
    case 'library':
      return liftSentence(i18n, why);
    case 'raw':
      return t('preflight.ways.why.raw', { arg: why.arg });
    case 'absent':
      return t('preflight.ways.why.absent');
    case 'none-fits':
      return t(way === 'system' ? 'preflight.ways.why.noneFitsSystem' : 'preflight.ways.why.noneFits');
    case 'lift':
      return t('preflight.ways.why.lift');
    case 'no-context':
      return t('preflight.ways.why.noContext');
    case 'too-big':
      return t('preflight.ways.why.tooBig', { total: gbFromMib(i18n, why.machineMib) });
    case 'already':
      return t('preflight.ways.why.already');
    case 'not-in-catalog':
      return t('preflight.ways.why.notInCatalog');
    case 'preview':
      return why.words === '' ? t('preflight.ways.why.previewNone') : t('preflight.ways.why.preview', { words: why.words });
    case 'no-hook':
      return t('preflight.ways.why.noHook');
    case 'hooks-skip':
      return t('preflight.ways.why.hooksSkip');
  }
}
