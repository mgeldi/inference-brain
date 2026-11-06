// Why an engine reports no speed, in the window's language. The daemon words the reason once, in
// English, and names it with a stable code (`request_telemetry.gap.code`); the window maps the code
// to a sentence of its own catalogs, so a German window never shows an English sentence for a reason
// it knows. A code this build does not know falls back to the daemon's sentence, so nothing is hidden.
import type { I18n, MessageKey } from '../../i18n';

/** The reasons this build can say in both languages, by the daemon's code (src/backend_kind/telemetry.rs). */
export const GAP_REASONS: Readonly<Record<string, MessageKey>> = {
  not_read: 'home.gap.reasonNotRead',
};

/** The sentence for the gap `code`: the catalog's when the code is known, else the daemon's own `reason`. */
export function gapReason(code: string, reason: string, i18n: I18n): string {
  const key = GAP_REASONS[code];
  return key === undefined ? reason : i18n.dynamic(key);
}
