// The words of an engine card that are worked out from the library's codes: the card's name, the
// reasons behind its place, the route onto the PC and the reason an engine cannot be used. Every
// sentence is a catalog key (`wizard.engine.*`); the codes are the library's (`api/ranking.ts`).
import type { Reason, Route } from '../../api';
import type { GpuVendorId } from '../../api/ranking';
import type { I18n } from '../../i18n';
import { familyOf } from '../engines/model';
import { familyName } from '../engines/words';
import type { EngineCard } from './engines';

/** The name of an engine in the setup wizard. */
export function cardName(i18n: I18n, card: Pick<EngineCard, 'backend' | 'family'>): string {
  return card.backend === 'polystrata' ? i18n.t('wizard.engine.names.polystrata') : familyName(i18n, card.family);
}

/** The name of the engine of a backend kind (`strata`), as a sentence says it; the kind itself for one this build has no name for. */
export function backendName(i18n: I18n, backend: string): string {
  const family = familyOf(backend);
  return family === null ? backend : cardName(i18n, { backend, family: family.id });
}

/** The one-line description of an engine. */
export function cardDescription(i18n: I18n, card: Pick<EngineCard, 'backend' | 'family'>): string {
  switch (card.backend) {
    case 'polystrata':
      return i18n.t('wizard.engine.polystrata');
    case 'strata':
      return i18n.t('wizard.engine.strata');
    case 'edge0':
      return i18n.t('wizard.engine.edge0');
    case 'basalt':
      return i18n.t('wizard.engine.basalt');
    case 'ninfer':
      return i18n.t('wizard.engine.ninfer');
    case 'vllm':
      return i18n.t('wizard.engine.vllm');
    case 'freetoken':
      return i18n.t('wizard.engine.freetoken');
    default:
      return i18n.t('wizard.engine.llama');
  }
}

function makers(i18n: I18n, vendors: readonly GpuVendorId[]): string {
  const names = vendors.flatMap((vendor) => (vendor === 'unknown' ? [] : [i18n.dynamic(`wizard.engine.makers.${vendor}`)]));
  return names.join(i18n.t('wizard.engine.makers.or'));
}

/** One reason as a short phrase, or `null` for a code this build has no words for. */
export function reasonWords(i18n: I18n, reason: Reason): string | null {
  const rate = reason.tokensPerSecond === null ? '' : i18n.format.rate(reason.tokensPerSecond);
  switch (reason.code) {
    case 'measured_fastest':
      return i18n.t('wizard.engine.why.measuredFastest', { rate, build: reason.build });
    case 'measured_slower':
      return i18n.t('wizard.engine.why.measuredSlower', { rate, build: reason.build, engine: backendName(i18n, reason.fastest) });
    case 'reads_most_models':
      return i18n.t('wizard.engine.why.readsMostModels');
    case 'moe_offload':
      return i18n.t('wizard.engine.why.moeOffload');
    case 'single_card':
      return i18n.t('wizard.engine.why.singleCard');
    case 'many_requests':
      return i18n.t('wizard.engine.why.manyRequests');
    case 'frugal':
      return i18n.t('wizard.engine.why.frugal');
    case 'moe_needs_memory':
      return i18n.t('wizard.engine.note.moeNeedsMemory');
    case 'moe_memory_unknown':
      return i18n.t('wizard.engine.note.moeMemoryUnknown');
    case 'runs_on_processor':
      return i18n.t('wizard.engine.note.runsOnProcessor');
    case 'no_gpu_found':
      return i18n.t('wizard.engine.note.noGpuFound');
    case 'prepared_models':
      return i18n.t('wizard.engine.note.preparedModels');
    case 'own_model_format':
      return i18n.t('wizard.engine.note.ownModelFormat');
    default:
      return null;
  }
}

/** The phrases of a list of reasons, in order; a code this build has no words for is left out. */
export function whyWords(i18n: I18n, reasons: readonly Reason[]): readonly string[] {
  return reasons.flatMap((reason) => {
    const words = reasonWords(i18n, reason);
    return words === null ? [] : [words];
  });
}

/**
 * The phrases of the "Note" line: the cautions, and a word that a measurement was taken with another
 * version of the engine than the one used here.
 */
export function noteWords(i18n: I18n, card: Pick<EngineCard, 'reasons' | 'cautions'>): readonly string[] {
  const differs = card.reasons.some((reason) => reason.buildDiffers);
  return [...whyWords(i18n, card.cautions), ...(differs ? [i18n.t('wizard.engine.note.buildDiffers')] : [])];
}

/**
 * The note line of a card. The cautions are about setting an engine up and the models it needs, so an
 * engine that is there has none; that a measurement used another version than the registered one is
 * about the engine that is there, and stays.
 */
export function cardNotes(i18n: I18n, card: Pick<EngineCard, 'reasons' | 'cautions' | 'installed'>): readonly string[] {
  return noteWords(i18n, { reasons: card.reasons, cautions: card.installed === null ? card.cautions : [] });
}

/** How an engine that can be used gets onto the PC, in a line; `null` for one that cannot be used. */
export function routeWords(i18n: I18n, route: Route, engine: string): string | null {
  switch (route.kind) {
    case 'automatic':
      return i18n.t('wizard.engine.route.automatic');
    case 'adopt':
      return i18n.t('wizard.engine.route.adopt', { engine });
    case 'guided':
      return i18n.t('wizard.engine.route.guided', { layer: route.layer });
    default:
      return null;
  }
}

/** Why an engine cannot be used here, as the end of "Not available on this PC: …". */
export function becauseWords(i18n: I18n, route: Route): string {
  if (route.kind === 'unavailable' && route.because === 'platform') return i18n.t('wizard.engine.because.platform');
  if (route.kind === 'unavailable') {
    const named = makers(i18n, route.vendors);
    return named === '' ? i18n.t('wizard.engine.because.needsAnyGpu') : i18n.t('wizard.engine.because.needsGpu', { makers: named });
  }
  return i18n.t('wizard.engine.because.unknown');
}
