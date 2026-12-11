// The words of the Roles table: what a cost, a model's state and a mode are called. The catalogs hold
// the sentences; this file chooses which one a value gets and fills it.
import type { I18n } from '../../i18n';
import { MIDDLE_DOT } from '../../lib/symbols';
import type { LastSwitch } from '../../api/roleUsage';
import { isModeWord, type Cost, type ModelState, type RoleView, type Unusable } from './model';

/** A mode in words: the everyday name of a word the daemon knows, the word itself for one it does not. */
export function modeLabel(mode: string | null, i18n: I18n): string {
  if (mode === null) return i18n.t('roles.mode.none');
  return isModeWord(mode) ? i18n.dynamic(`roles.mode.${mode}`) : mode;
}

const UNUSABLE_TEXT = {
  downloading: 'roles.cost.downloading',
  missing: 'roles.cost.missing',
  engine: 'roles.cost.engine',
  unknown: 'roles.cost.unknown',
  lent: 'roles.cost.lent',
  paused: 'roles.cost.paused',
  stopped: 'roles.cost.stopped',
  unavailable: 'roles.cost.unavailable',
  fixed: 'roles.cost.fixed',
} as const satisfies Record<Exclude<Unusable, 'mode'>, string>;

const CURRENT_TEXT = {
  ready: 'roles.cost.current',
  waiting: 'roles.cost.currentWaiting',
  sleeping: 'roles.cost.currentWake',
} as const;

export interface CostWords {
  readonly text: string;
  /** A sentence under the words on hover and focus: where a figure comes from. */
  readonly hint: string | null;
}

/** What a request to a role costs, in a sentence. */
export function costWords(cost: Cost, i18n: I18n): CostWords {
  const { t, format } = i18n;
  switch (cost.kind) {
    case 'immediate':
      return { text: t('roles.cost.immediate'), hint: null };
    case 'waiting':
      return { text: t('roles.cost.waiting'), hint: null };
    case 'restart':
      return cost.seconds === null
        ? { text: t('roles.cost.restart'), hint: null }
        : { text: t('roles.cost.restartAbout', { time: format.duration(cost.seconds * 1000) }), hint: t('roles.cost.restartAboutHint') };
    case 'switch':
      return { text: t('roles.cost.switch'), hint: null };
    case 'start':
      return { text: t('roles.cost.start'), hint: null };
    case 'wake':
      return { text: t('roles.cost.wake'), hint: null };
    case 'ownPort':
      return { text: cost.port === null ? t('roles.cost.ownPortNoPort') : t('roles.cost.ownPort', { port: String(cost.port) }), hint: null };
    case 'current':
      return { text: t(CURRENT_TEXT[cost.state], { model: cost.model }), hint: t('roles.cost.currentHint') };
    case 'unusable':
      return {
        text: cost.why === 'mode' ? t('roles.cost.mode', { mode: modeLabel(cost.mode ?? null, i18n) }) : i18n.t(UNUSABLE_TEXT[cost.why]),
        hint: null,
      };
  }
}

/** The state of a role's model, in words (`runs`, `downloading, 38 %`). */
export function stateWords(state: ModelState, i18n: I18n): string {
  const { t, format } = i18n;
  switch (state.kind) {
    case 'running':
      return t('roles.state.running');
    case 'loading':
      return t('roles.state.loading');
    case 'restoring':
      return t('roles.state.restoring');
    case 'sleeping':
      return t('roles.state.sleeping');
    case 'otherMode':
      return t('roles.state.otherMode');
    case 'idle':
      return t('roles.state.idle');
    case 'downloading':
      return state.percent === null ? t('roles.state.downloading') : t('roles.state.downloadingAt', { percent: format.percent(state.percent / 100) });
    case 'missing':
      return t('roles.state.missing');
    case 'engineMissing':
      return t('roles.state.engineMissing');
    case 'lent':
      return t('roles.state.lent');
    case 'sidecar':
      return state.port === null ? t('roles.state.sidecarNoPort') : t('roles.state.sidecar', { port: String(state.port) });
    case 'unknown':
      return t('roles.state.unknown');
  }
}

/** The line under a role's model: the mode it is asked in and the state it is in. */
export function modelLine(view: RoleView, i18n: I18n): string {
  if (view.state.kind === 'unknown') return stateWords(view.state, i18n);
  return [modeLabel(view.role.mode, i18n), stateWords(view.state, i18n)].join(` ${MIDDLE_DOT} `);
}

/** The last switch of the day in a line: the moment and the models it moved between. A switch out of
 * a launch the endpoint did not have (a cold start) names no model it moved from, so the line drops
 * the arrow and says what was started. */
export function lastSwitchLine(last: LastSwitch, i18n: I18n): string {
  const { t, format } = i18n;
  const time = format.clock(last.at_ms);
  return last.from === '' ? t('roles.rules.lastStarted', { time, to: last.to }) : t('roles.rules.lastValue', { time, from: last.from, to: last.to });
}
