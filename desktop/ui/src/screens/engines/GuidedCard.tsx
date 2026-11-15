// The guided manual route: an engine that cannot be installed from here (vLLM on Windows runs in
// WSL2, which Windows only sets up for an administrator) as a short list of steps. A step that the
// daemon has detected is ticked and says what was found; the one to do now carries its command to
// copy. "Check now" has no action behind it yet, so it is drawn held back, with its reason.
import { Check, Copy } from 'lucide-react';

import { CopyRow } from '../../components/domain/CopyRow';
import { Button } from '../../components/ui/Button';
import { Card, CardBody, CardHeader } from '../../components/ui/Card';
import { Icon } from '../../components/ui/Icon';
import { useCopyFeedback } from '../../lib/useCopyFeedback';
import { cn } from '../../lib/cn';
import { useI18n } from '../../i18n/react';
import type { I18n } from '../../i18n';
import { copyText } from './clipboard';
import type { Missing } from './model';
import { ReasonButton } from './ReasonButton';

const STEPS = ['wsl', 'gpu', 'install', 'check'] as const;
type StepId = (typeof STEPS)[number];

interface Step {
  readonly id: StepId;
  readonly done: boolean;
  readonly found: string | null;
}

/** The four steps, with what the daemon has found of each (nothing, without facts). */
function stepsOf(row: Missing): readonly Step[] {
  return STEPS.map((id) => {
    const fact = row.guided?.steps.find((candidate) => candidate.id === id);
    return { id, done: fact?.done ?? false, found: fact?.found ?? null };
  });
}

function titleOf(id: StepId, engine: string, i18n: I18n): string {
  switch (id) {
    case 'wsl':
      return i18n.t('engines.guided.wsl.title');
    case 'gpu':
      return i18n.t('engines.guided.gpu.title');
    case 'install':
      return i18n.t('engines.guided.install.title', { engine });
    case 'check':
      return i18n.t('engines.guided.check.title');
  }
}

function bodyOf(id: StepId, engine: string, i18n: I18n): string {
  switch (id) {
    case 'wsl':
      return i18n.t('engines.guided.wsl.body');
    case 'gpu':
      return i18n.t('engines.guided.gpu.body');
    case 'install':
      return i18n.t('engines.guided.install.body');
    case 'check':
      return i18n.t('engines.guided.check.body', { engine });
  }
}

/** The steps as plain text, to paste into a note or a terminal window. */
export function stepsAsText(row: Missing, engine: string, i18n: I18n): string {
  return stepsOf(row)
    .map((step, index) => {
      const lines = [`${String(index + 1)}. ${titleOf(step.id, engine, i18n)}`, `   ${bodyOf(step.id, engine, i18n)}`];
      if (step.id === 'install' && row.guided?.command != null) lines.push(`   ${row.guided.command}`);
      return lines.join('\n');
    })
    .join('\n');
}

function Marker({ done, number, current, doneLabel }: { readonly done: boolean; readonly number: number; readonly current: boolean; readonly doneLabel: string }) {
  if (done) {
    return (
      <span role="img" aria-label={doneLabel} className="grid size-[22px] place-items-center text-good">
        <Icon icon={Check} size={16} />
      </span>
    );
  }
  return (
    <span
      aria-hidden="true"
      className={cn(
        'grid size-[22px] place-items-center rounded-full border text-xs font-medium tabular-nums',
        current ? 'border-fg-2 text-fg' : 'border-line-strong text-fg-2',
      )}
    >
      {number}
    </span>
  );
}

interface GuidedCardProps {
  readonly row: Missing;
  readonly engine: string;
}

export function GuidedCard({ row, engine }: GuidedCardProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const steps = stepsOf(row);
  const checked = row.guided !== null;
  const currentIndex = steps.findIndex((step) => !step.done);
  const current = currentIndex < 0 ? steps.length - 1 : currentIndex;
  const { copied, copy } = useCopyFeedback();
  const command = row.guided?.command ?? null;
  // The route's own tested version: it installs vLLM's Linux build in WSL2, whose pin may differ from the native one.
  const tested = row.guided?.version ?? row.pinned;
  return (
    <Card aria-labelledby="engine-card-title">
      <CardHeader
        title={<span id="engine-card-title">{t('engines.panel.setUp', { engine })}</span>}
        meta={checked ? t('engines.guided.meta', { current: current + 1, total: steps.length }) : undefined}
        level={2}
      />
      <CardBody className="grid gap-4">
        <p className="m-0 text-fg-2">{t(checked ? 'engines.guided.intro' : 'engines.guided.introUnchecked', { engine })}</p>
        <ol className="m-0 grid list-none p-0">
          {steps.map((step, index) => (
            <li key={step.id} className="grid grid-cols-[24px_minmax(0,1fr)] gap-x-3 gap-y-1 border-t border-line py-3 first:border-t-0 first:pt-0">
              <Marker done={step.done} number={index + 1} current={index === current && checked} doneLabel={t('engines.guided.done')} />
              <b className="font-medium">{titleOf(step.id, engine, i18n)}</b>
              <p className="col-2 m-0 text-xs text-fg-3">
                {step.done && step.found !== null ? t('engines.guided.detected', { found: step.found }) : bodyOf(step.id, engine, i18n)}
              </p>
              {step.id === 'install' && command !== null ? (
                <div className="col-2 mt-2 grid gap-1.5">
                  <CopyRow value={command} copyLabel={t('engines.guided.copyCommand')} copiedLabel={t('engines.guided.copied')} onCopy={copyText} />
                  {tested === null ? null : <p className="m-0 text-xs text-fg-3">{t('engines.guided.testedNote', { version: tested })}</p>}
                </div>
              ) : null}
              {step.id === 'check' ? (
                <div className="col-2 mt-2 flex flex-wrap items-center gap-1.5">
                  <ReasonButton variant="secondary" label={t('engines.guided.checkNow')} reason={t('engines.guided.checkReason')} />
                  <Button
                    variant="ghost"
                    size="sm"
                    icon={copied ? Check : Copy}
                    onClick={() => {
                      void copy(() => copyText(stepsAsText(row, engine, i18n)));
                    }}
                  >
                    {copied ? t('engines.guided.textCopied') : t('engines.guided.copyText')}
                  </Button>
                </div>
              ) : null}
            </li>
          ))}
        </ol>
      </CardBody>
    </Card>
  );
}
