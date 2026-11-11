// The reason of a strict check's row, in the window's language (PL1). The report carries each
// finding as a row with a stable `code` (`PreflightIssue` of the library, `doctor::codes`): the
// window maps the code — `settings.diagnostics.check.reason.*`, in English and in German, where the
// English value is the check's own words for that kind. A code with no row here, and a report of an
// older shell that carries no codes at all, keeps the check's sentence behind a lead that marks it
// as its words. Nothing here matches a sentence.
import type { I18n, MessageKey } from '../../i18n';
import type { ModelIssue } from './doctor';

/** The reasons the window words, by the code the report carries. */
export const REASON_KEYS = {
  executable_missing: 'settings.diagnostics.check.reason.executable_missing',
  model_file_missing: 'settings.diagnostics.check.reason.model_file_missing',
  model_directory_missing: 'settings.diagnostics.check.reason.model_directory_missing',
  no_model_artifact: 'settings.diagnostics.check.reason.no_model_artifact',
  kernels_not_cached: 'settings.diagnostics.check.reason.kernels_not_cached',
  kernels_jit_off: 'settings.diagnostics.check.reason.kernels_jit_off',
} as const satisfies Record<string, MessageKey>;

/** The kinds the window has words for: the reasons whose sentence names no word of its own. */
export type ReasonCode = keyof typeof REASON_KEYS;

function isCode(code: string): code is ReasonCode {
  return Object.hasOwn(REASON_KEYS, code);
}

/** The reason's words: the window's own for a code it knows, the check's sentence for one it does not. */
export function reasonWords(i18n: I18n, issue: ModelIssue): string {
  if (issue.code === undefined || !isCode(issue.code)) {
    return i18n.t('settings.diagnostics.check.said', { sentence: issue.reason });
  }
  return i18n.t(REASON_KEYS[issue.code]);
}
