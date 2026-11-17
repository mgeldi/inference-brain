// The consequence line of the bar under the page, as data: which glyph, which lead sentence in bold,
// and what follows it. Pure, so that a test reads every state of the bar in both languages.
import type { GlyphName } from '../../components/state/glyphs';
import type { I18n } from '../../i18n';
import { MIDDLE_DOT } from '../../lib/symbols';
import type { Phase } from './useApply';
import type { Restart } from './restart';
import { bytesText } from '../models/words';
import { restartText, changeText, type ChangeWords } from './words';

export type BarTone = 'clean' | 'pending' | 'nofit' | 'failed' | 'busy';

export interface BarInput {
  readonly running: boolean;
  /** The pending changes, in the page's order; empty when nothing is staged. */
  readonly changes: readonly ChangeWords[];
  readonly nofit: boolean;
  readonly phase: Phase;
  readonly restart: Restart;
  readonly savesConversation: boolean;
  /** An entry is typed that cannot be saved yet: the bar says so and holds the apply back. */
  readonly held?: boolean;
  /** Whether applying restarts the model that runs (`false` for a new name alone); the default is that it does when it runs. */
  readonly restarts?: boolean;
  /** The name of the model's engine, which the refusal of an install without its picture reader program says ("This Edge0 install ..."). */
  readonly engine: string;
}

export interface BarWords {
  readonly tone: BarTone;
  readonly glyph: GlyphName | null;
  /** In bold: the changes, or the headline of a refusal. */
  readonly lead: string;
  /** After the lead, `fg-2`. */
  readonly rest: string;
  /** Whether apply is possible from this state (the page adds what it knows besides: a preview in flight). */
  readonly canApply: boolean;
  /** The label of the apply button. */
  readonly applyLabel: 'apply' | 'save' | 'saving' | 'restarting';
  /** How much of the picture reader has come down, in percent, while it does; `null` otherwise. */
  readonly progress: number | null;
  /** The bar offers to choose the reader file: no picture reader was found. */
  readonly chooseFile: boolean;
  /** The bar offers the logs: the words of a failure say that its details are there. */
  readonly openLogs: boolean;
}

type Said = Pick<BarWords, 'tone' | 'glyph' | 'lead' | 'rest' | 'canApply'>;

type VisionFailedPhase = Extract<Phase, { kind: 'vision-failed' }>;

/**
 * The images switch that did not go through, in words: the page's own for a refusal it knows and for a
 * failed download, the product's general words for any other failure, and, when the other changes were
 * applied all the same, that they were. `engine` names the engine in the refusal of an install that has
 * no picture reader program.
 */
function visionFailed(i18n: I18n, phase: VisionFailedPhase, engine: string): string {
  const { t } = i18n;
  const why = phase.failure === 'error' ? t('home.action.refused') : i18n.dynamic(`modelDetail.vision.refusal.${phase.failure === 'download' ? 'failed' : phase.failure}`, { engine });
  return phase.applied ? `${t('modelDetail.bar.visionPartly')} ${why}` : why;
}

function words(i18n: I18n, input: BarInput): Said {
  const { t } = i18n;
  const { phase } = input;
  if (phase.kind === 'save-failed') {
    return { tone: 'failed', glyph: 'failed', lead: '', rest: t('modelDetail.bar.saveFailed', { words: phase.words === '' ? t('modelDetail.bar.noReason') : phase.words }), canApply: input.changes.length > 0 && !input.nofit && input.held !== true };
  }
  if (phase.kind === 'vision-failed') {
    return { tone: 'failed', glyph: 'failed', lead: '', rest: visionFailed(i18n, phase, input.engine), canApply: input.changes.length > 0 && !input.nofit && input.held !== true };
  }
  if (phase.kind === 'fetching') {
    // Until the job says how many bytes come, the reader is being looked for.
    const reader = phase.total === null ? t('modelDetail.bar.lookingForReader') : t('modelDetail.bar.fetchingReader', { done: bytesText(phase.done, i18n), total: bytesText(phase.total, i18n) });
    return { tone: 'busy', glyph: 'loading', lead: input.changes.map((change) => changeText(i18n, change)).join(` ${MIDDLE_DOT} `), rest: reader, canApply: false };
  }
  if (phase.kind === 'restart-failed') {
    return { tone: 'failed', glyph: 'failed', lead: '', rest: t('modelDetail.bar.restartFailed', { words: phase.words === '' ? t('modelDetail.bar.noReason') : phase.words }), canApply: false };
  }
  if (phase.kind === 'saving' || phase.kind === 'restarting') {
    return { tone: 'busy', glyph: 'loading', lead: input.changes.map((change) => changeText(i18n, change)).join(` ${MIDDLE_DOT} `), rest: '', canApply: false };
  }
  if (input.nofit) {
    return { tone: 'nofit', glyph: 'failed', lead: t('modelDetail.bar.nofit'), rest: t('modelDetail.bar.nofitHow'), canApply: false };
  }
  if (input.held === true) {
    return { tone: 'pending', glyph: null, lead: input.changes.map((change) => changeText(i18n, change)).join(` ${MIDDLE_DOT} `), rest: t('modelDetail.bar.entryOpen'), canApply: false };
  }
  if (input.changes.length === 0) {
    return input.running
      ? { tone: 'clean', glyph: 'ready', lead: '', rest: t('modelDetail.bar.clean'), canApply: false }
      : { tone: 'clean', glyph: null, lead: '', rest: t('modelDetail.bar.cleanIdle'), canApply: false };
  }
  return {
    tone: 'pending',
    glyph: null,
    lead: input.changes.map((change) => changeText(i18n, change)).join(` ${MIDDLE_DOT} `),
    rest: input.restarts === false ? t('modelDetail.bar.noRestart') : restartText(i18n, input.restart, input.savesConversation),
    canApply: true,
  };
}

export function barOf(i18n: I18n, input: BarInput): BarWords {
  const base = words(i18n, input);
  const restarts = input.running && input.restarts !== false;
  const { phase } = input;
  const applyLabel = phase.kind === 'saving' || phase.kind === 'fetching' ? 'saving' : phase.kind === 'restarting' ? 'restarting' : restarts ? 'apply' : 'save';
  const progress = phase.kind === 'fetching' && phase.total !== null && phase.total > 0 ? Math.min(100, (phase.done / phase.total) * 100) : null;
  const failed = phase.kind === 'vision-failed' ? phase.failure : null;
  return { ...base, applyLabel, progress, chooseFile: failed === 'no_projector_found', openLogs: failed === 'error' || failed === 'download' };
}
