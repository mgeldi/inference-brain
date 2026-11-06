// The strip of the running model: one card at the top of the start page that says which model
// serves, what it is, how it stands and how it answers, and offers the actions of that state. It
// takes the place of the page head, whose title, state line and "Switch model" button it makes
// redundant (`stripModel.ts` works the row out of the same state and keeps the head's actions), and
// it carries the quick test the Connect card used to hold: "Test" sends the sample, and the answer
// opens inside this card. The page keeps a level-1 heading in the model's name, said to a screen
// reader where the row shows it as a button.
import { ArrowRight, ChevronsUpDown, Power, X } from 'lucide-react';
import type { LucideIcon } from 'lucide-react';
import { useRef, useState } from 'react';
import type { ReactNode, SyntheticEvent } from 'react';

import { ModelPicker } from '../../components/domain/ModelPicker';
import { StateGlyph } from '../../components/state/StateGlyph';
import { StatusPill } from '../../components/state/StatusPill';
import { Button, IconButton } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { Input } from '../../components/ui/Field';
import { Icon } from '../../components/ui/Icon';
import { Progress } from '../../components/ui/Progress';
import { cn } from '../../lib/cn';
import { NBSP } from '../../i18n';
import { MIDDLE_DOT } from '../../lib/symbols';
import { useI18n } from '../../i18n/react';
import type { Format, MessageKey } from '../../i18n';
import { usePickerModels } from '../models/usePicker';
import { HeadMenu } from './HeadMenu';
import { ACTION_HANDLER, actionSpec, type HeadHandlers } from './HomeHead';
import type { StripButton, StripModel } from './stripModel';
import { useSampleTest, type SampleTest } from './useSampleTest';
import type { ActionName } from './useHomeActions';

/** The words and the icon of the row's own two buttons; every other button is the head's. */
const OWN: Readonly<Record<Extract<StripButton, 'test' | 'stop'>, { readonly label: 'home.test.run' | 'home.strip.stop'; readonly icon: LucideIcon }>> = {
  test: { label: 'home.test.run', icon: ArrowRight },
  stop: { label: 'home.strip.stop', icon: Power },
};

/** How long an answer took, and the one word an engine that reports no speed calls for. */
function answerTime(ms: number, format: Format, speedNotReported: boolean, t: (key: MessageKey) => string): string {
  const time = `${format.number(ms / 1000, 2)}${NBSP}${t('unit.second')}`;
  return speedNotReported ? `${time} ${MIDDLE_DOT} ${t('home.test.speedNotReported')}` : time;
}

interface TestAnswerProps {
  readonly test: SampleTest;
  readonly speedNotReported: boolean;
  /** The field of "Your own text …" is open above this row: its entry is not needed there again. */
  readonly ownTextOpen: boolean;
  readonly onOwnText: () => void;
}

/** The answer of the test, inside the strip: what the model said, how long it took, what was sent. */
function TestAnswer({ test, speedNotReported, ownTextOpen, onOwnText }: TestAnswerProps) {
  const { t, format } = useI18n();
  const outcome = test.outcome;
  const close = (
    <IconButton icon={X} label={t('home.strip.closeAnswer')} dense small onClick={test.clear} />
  );
  if (test.busy) {
    return (
      <>
        <StateGlyph name="loading" className="mt-0.5" />
        <span className="text-fg-3">{t('home.test.waiting')}</span>
        {close}
      </>
    );
  }
  if (outcome === null) return null;
  if (outcome.kind === 'failed') {
    return (
      <>
        <StateGlyph name="failed" className="mt-0.5" />
        <span className="col-span-2 text-bad-fg">{outcome.words}</span>
        {close}
      </>
    );
  }
  return (
    <>
      <StateGlyph name="ready" className="mt-0.5" />
      <span className="min-w-0 [overflow-wrap:anywhere]">
        {outcome.text === '' ? t('home.test.emptyAnswer') : t('home.test.quote', { text: outcome.text })}
      </span>
      <span className="text-xs leading-[18px] whitespace-nowrap text-fg-3 tabular-nums">{answerTime(outcome.ms, format, speedNotReported, t)}</span>
      {close}
      <p className="m-0 col-span-2 flex flex-wrap items-baseline gap-x-2 text-xs leading-[18px] text-fg-3">
        <span>{test.sent === null ? '' : t('home.strip.sent', { text: test.sent })}</span>
        <span>{t('home.strip.notSaved')}</span>
        {ownTextOpen ? null : (
          <Button size="sm" variant="ghost" className="px-1 text-xs text-fg-2" onClick={onOwnText}>
            {t('home.strip.ownText')}
          </Button>
        )}
      </p>
    </>
  );
}

interface RunningStripProps {
  readonly strip: StripModel;
  readonly handlers: HeadHandlers;
  /** The action whose call has not answered yet. */
  readonly pending: ActionName | null;
  /** The model the test answers from, or `null` where none can answer (the row offers no test then). */
  readonly testModel: string | null;
  /** The engine reports no request figures, so a test says its speed is not reported. */
  readonly speedNotReported: boolean;
  /** Lines under the row: the words of a failed action, the note of a model that stopped. */
  readonly children?: ReactNode;
}

/** The strip of the running model. Give it a `key` of the model: a switch starts the test over. */
export function RunningStrip({ strip, handlers, pending, testModel, speedNotReported, children }: RunningStripProps) {
  const { t } = useI18n();
  const picker = usePickerModels('start');
  const nameRef = useRef<HTMLButtonElement>(null);
  const test = useSampleTest(testModel);
  const [ownText, setOwnText] = useState(false);
  const [draft, setDraft] = useState(() => t('home.test.prompt'));
  const busy = pending !== null;

  const sendOwn = (event: SyntheticEvent): void => {
    event.preventDefault();
    test.send(draft);
  };
  const openOwnText = (): void => {
    setOwnText(true);
  };

  /** The menu's "Switch model": the list lives on the name, so the entry opens that button. */
  const openSwitch = (): void => {
    requestAnimationFrame(() => nameRef.current?.click());
  };

  const identity = strip.pickable ? (
    <ModelPicker
      label={t('home.head.switchModel')}
      options={picker.options}
      words={picker.words}
      value={strip.key}
      align="start"
      disabled={busy}
      onValueChange={(model) => {
        handlers.onPick?.(model, nameRef.current);
      }}
      // The name is the opener of the list and of the memory check, so it keeps the focus while its
      // own switch runs (a disabled button cannot hold it); every other call of the page quietens it.
      trigger={
        <button
          ref={nameRef}
          type="button"
          data-strip-name=""
          aria-haspopup="listbox"
          title={t('home.head.switchModel')}
          aria-busy={pending === 'switch' ? true : undefined}
          disabled={busy && pending !== 'switch'}
          className="ib-strip-name"
        >
          <span>{strip.name}</span>
          <Icon icon={ChevronsUpDown} size={14} />
        </button>
      }
    />
  ) : (
    <span className="ib-strip-name static">{strip.name}</span>
  );

  /** What a button of the row does: the test sends the sample, every other one calls the page's own. */
  const clickOf = (button: StripButton): (() => void) | undefined => {
    if (button === 'test') {
      return () => {
        test.send(t('home.test.prompt'));
      };
    }
    if (button === 'stop') return handlers.onStop;
    return handlers[ACTION_HANDLER[button]];
  };

  /** The action a button is doing right now, so that it shows itself busy and nothing else is pressed. */
  const runningOf = (button: StripButton): boolean =>
    button !== 'test' && button !== 'stop' && actionSpec(button).pending !== undefined && pending === actionSpec(button).pending;

  const buttons = strip.buttons.map((button) => {
    const own = button === 'test' || button === 'stop';
    const spec = own ? OWN[button] : { label: actionSpec(button).label, icon: actionSpec(button).icon };
    const running = runningOf(button);
    return (
      <Button
        key={button}
        variant={strip.primary === button ? 'primary' : button === 'stop' ? 'danger' : button === 'logs' ? 'ghost' : 'secondary'}
        icon={spec.icon}
        busy={running}
        disabled={busy && !running}
        onClick={running ? undefined : clickOf(button)}
      >
        {t(spec.label)}
      </Button>
    );
  });

  return (
    <Card aria-label={t('home.strip.label')} className="ib-strip mb-6">
      <div className="ib-strip-in">
        <div className="ib-strip-id">
          <h1 className="sr-only m-0">{strip.name}</h1>
          {identity}
          {strip.sub === null ? null : <div className="ib-strip-sub">{strip.sub}</div>}
        </div>
        <StatusPill className="ib-strip-pill" state={strip.pill.glyph} label={strip.pill.label} />
        <div className="ib-strip-figs">
          {strip.figures.map((figure) => (
            // The figure names itself for a test: the words of its label change with the language.
            <div key={figure.id} className="ib-strip-fig" data-strip-figure={figure.id} title={figure.tooltip}>
              <span>{figure.label}</span>
              <b className={cn('ib-strip-figure', figure.value === null && 'text-fg-3')}>{figure.display}</b>
              {figure.note === null ? null : <em>{figure.note}</em>}
            </div>
          ))}
        </div>
        <div className="ib-strip-acts">
          {buttons}
          <HeadMenu entries={strip.more} handlers={handlers} pending={pending} fallback={strip.fallback} onSwitch={strip.pickable ? openSwitch : undefined} />
        </div>
      </div>
      {strip.bar === null ? null : <Progress className="mx-5 mb-4" value={strip.bar} label={t('home.strip.bar', { percent: strip.bar })} />}
      {testModel === null ? null : (
        <div className="border-t border-line">
          {ownText ? (
            <form className="p-4" onSubmit={sendOwn}>
              <div className="flex gap-2">
                <Input
                  aria-label={t('home.test.label')}
                  value={draft}
                  disabled={test.busy}
                  className="flex-1"
                  onChange={(event) => {
                    setDraft(event.target.value);
                  }}
                />
                <Button type="submit" icon={ArrowRight} busy={test.busy} disabled={!test.busy && draft.trim() === ''}>
                  {t(test.busy ? 'home.test.running' : 'home.test.run')}
                </Button>
              </div>
              <p className="m-0 mt-2.5 text-xs leading-[18px] text-fg-3">{t('home.test.helper')}</p>
            </form>
          ) : null}
          {test.busy || test.outcome !== null ? (
            <div role="status" aria-label={t('home.strip.answer')} className="ib-strip-answer">
              <TestAnswer test={test} speedNotReported={speedNotReported} ownTextOpen={ownText} onOwnText={openOwnText} />
            </div>
          ) : null}
        </div>
      )}
      {children == null ? null : <div className="px-5 pb-4">{children}</div>}
    </Card>
  );
}
