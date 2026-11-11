// The words of a quick test that did not go through. The product service ends the test with a
// sentence (`job.error`, English) and, for the refusals it knows, a code (`job.result.error_code`):
// the gateway's own words (`not_authorised`, `host_forbidden`, `gateway_token_unavailable`) and the
// two of the key store (`key_missing`, `key_unreadable`). The window words a code in the language
// it speaks; a code it does not know, and a failure with none, keep the service's sentence. The
// raw body of a refusal never reaches this far: the service has read it already.
import { z } from 'zod';

import type { I18n, MessageKey } from '../../i18n';

const FailureResultSchema = z.object({ error_code: z.string() });

/** The catalog key of each code the test knows. */
const WORDS: Readonly<Record<string, MessageKey>> = {
  not_authorised: 'home.test.failure.notAuthorised',
  gateway_token_unavailable: 'home.test.failure.tokenUnavailable',
  host_forbidden: 'home.test.failure.hostForbidden',
  key_missing: 'home.test.failure.keyMissing',
  key_unreadable: 'home.test.failure.keyUnreadable',
  sample_token_limit: 'home.test.failure.tokenLimit',
  sample_no_content: 'home.test.failure.noContent',
};

/** What the failed job `job` says, in the window's language; the fallback when it says nothing. */
export function testFailureWords(job: { readonly error: string | null; readonly result?: unknown }, i18n: I18n): string {
  const parsed = FailureResultSchema.safeParse(job.result);
  const key = parsed.success ? WORDS[parsed.data.error_code] : undefined;
  if (key !== undefined) return i18n.dynamic(key);
  return job.error === null || job.error === '' ? i18n.t('home.test.failed') : job.error;
}
