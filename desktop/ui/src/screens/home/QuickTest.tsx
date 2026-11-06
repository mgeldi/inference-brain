// The quick test under the connection values: one message to the model through the public address,
// the answer, and how long it took. A test that did not go through says why in the window's own
// words (`testFailure.ts`). The measuring and the job are the strip's own (`useSampleTest.ts`), so
// the wizard, the Connect card and the strip of the running model all say the same about an answer.
import { ArrowRight } from 'lucide-react';
import { useState } from 'react';
import type { SyntheticEvent } from 'react';

import { StateGlyph } from '../../components/state/StateGlyph';
import { Button } from '../../components/ui/Button';
import { Input } from '../../components/ui/Field';
import { cn } from '../../lib/cn';
import { useI18n } from '../../i18n/react';
import { NBSP } from '../../i18n';
import { MIDDLE_DOT } from '../../lib/symbols';
import { useSampleTest } from './useSampleTest';

interface QuickTestProps {
  /** The model the test is sent to: the one that serves. */
  readonly model: string;
  /** The engine reports no request figures, so the line says the speed is not reported. */
  readonly speedNotReported: boolean;
}

/** The quick test. Give it a `key` of the model: a switch starts it over. */
export function QuickTest({ model, speedNotReported }: QuickTestProps) {
  const { t, format } = useI18n();
  const [prompt, setPrompt] = useState(() => t('home.test.prompt'));
  const test = useSampleTest(model);
  const busy = test.busy;
  const outcome = test.outcome;

  const send = (event: SyntheticEvent): void => {
    event.preventDefault();
    test.send(prompt);
  };

  const timing = (ms: number): string => {
    const time = `${format.number(ms / 1000, 2)}${NBSP}${t('unit.second')}`;
    return speedNotReported ? `${time} ${MIDDLE_DOT} ${t('home.test.speedNotReported')}` : time;
  };
  return (
    <form className="border-t border-line p-4" onSubmit={send}>
      <div className="flex gap-2">
        <Input
          aria-label={t('home.test.label')}
          value={prompt}
          disabled={busy}
          className="flex-1"
          onChange={(event) => {
            setPrompt(event.target.value);
          }}
        />
        <Button type="submit" icon={ArrowRight} busy={busy} disabled={!busy && prompt.trim() === ''}>
          {t(busy ? 'home.test.running' : 'home.test.run')}
        </Button>
      </div>
      <div aria-live="polite" className={cn('grid grid-cols-[16px_minmax(0,1fr)_auto] items-start gap-2.5', (busy || outcome !== null) && 'mt-2.5')}>
        {busy ? (
          <>
            <StateGlyph name="loading" className="mt-0.5" />
            <span className="text-fg-3">{t('home.test.waiting')}</span>
          </>
        ) : outcome === null ? null : outcome.kind === 'answer' ? (
          <>
            <StateGlyph name="ready" className="mt-0.5" />
            <span className="line-clamp-4">{outcome.text === '' ? t('home.test.emptyAnswer') : t('home.test.quote', { text: outcome.text })}</span>
            <span className="text-xs leading-5 whitespace-nowrap text-fg-3 tabular-nums">{timing(outcome.ms)}</span>
          </>
        ) : (
          <>
            <StateGlyph name="failed" className="mt-0.5" />
            <span className="col-span-2 text-bad-fg">{outcome.words}</span>
          </>
        )}
      </div>
      <p className="m-0 mt-2.5 text-xs leading-[18px] text-fg-3">{t('home.test.helper')}</p>
    </form>
  );
}
