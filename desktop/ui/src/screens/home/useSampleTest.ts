// The job of the quick test, without the words around it: send one message to the model through the
// public address and hold what came back. The window measures the time itself (from sending to the
// moment the job reports its answer): the sample job carries the text only, so there is no token
// count and no speed here. The form under the connection values and the strip of the running model
// both send through this one hook, so both say the same about the same answer.
import { useEffect, useRef, useState } from 'react';
import { z } from 'zod';

import { useApi } from '../../app/AppContext';
import { useI18n } from '../../i18n/react';
import { testFailureWords } from './testFailure';
import { failureWords, useJob } from './useHomeActions';

/** What the sample job answers with (`{ model, response }` of the product service). */
const SampleResultSchema = z.object({ response: z.string() });

export type TestOutcome =
  | { readonly kind: 'answer'; readonly text: string; readonly ms: number }
  | { readonly kind: 'failed'; readonly words: string };

export interface SampleTest {
  /** A test is on its way: the job has not reported its answer yet. */
  readonly busy: boolean;
  /** What the last test ended with, or `null` while none ran or after it was closed. */
  readonly outcome: TestOutcome | null;
  /** The message that was sent, as it stands for the answer that is shown. */
  readonly sent: string | null;
  /** Sends `prompt`, and does nothing while a test already runs or the message is blank. */
  readonly send: (prompt: string) => void;
  /** Takes the answer away: the row that showed it is gone, and a new test can start. */
  readonly clear: () => void;
}

/** The quick test of `model`, or nothing at all while no model answers (`null` where none serves). */
export function useSampleTest(model: string | null): SampleTest {
  const i18n = useI18n();
  const { t } = i18n;
  const api = useApi();
  const [jobId, setJobId] = useState<string | null>(null);
  const [outcome, setOutcome] = useState<TestOutcome | null>(null);
  const [sent, setSent] = useState<string | null>(null);
  const sentAt = useRef(0);
  const job = useJob(jobId);

  // The job's end is the answer: its text, or its own words when it failed.
  useEffect(() => {
    if (job === null || job.status === 'queued' || job.status === 'running') return;
    const ms = performance.now() - sentAt.current;
    const parsed = SampleResultSchema.safeParse(job.result);
    if (job.status === 'succeeded' && parsed.success) {
      setOutcome({ kind: 'answer', text: parsed.data.response.trim(), ms });
    } else {
      setOutcome({ kind: 'failed', words: testFailureWords(job, i18n) });
    }
    setJobId(null);
  }, [job, i18n, t]);

  const send = (prompt: string): void => {
    const message = prompt.trim();
    // Nothing to send to, or a test already on its way, or a message that is blank: the button says it.
    if (model === null || jobId !== null || message === '') return;
    setOutcome(null);
    setSent(message);
    sentAt.current = performance.now();
    api
      .dispatch({ action: 'sample_inference', model, prompt: message })
      .then(setJobId)
      .catch((error: unknown) => {
        setOutcome({ kind: 'failed', words: failureWords(error, t('home.test.failed')) });
      });
  };

  return {
    busy: jobId !== null,
    outcome,
    sent,
    send,
    clear: () => {
      setOutcome(null);
      setSent(null);
    },
  };
}
