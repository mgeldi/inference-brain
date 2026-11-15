// The body of the wizard: the steps on the left (the finished ones are checked and can be gone back
// to), the step in the middle, and the bar at the bottom with the way back, where the person is,
// and the one primary action of the step. 36 px buttons live here and nowhere else (DESIGN.md: the
// first run is the one place for the large size). Each step draws its own shell, so the primary
// action of a step is plain props, not a registry.
import { ArrowLeft, ArrowRight, Check } from 'lucide-react';
import { useEffect, useRef } from 'react';
import type { ReactNode } from 'react';

import { Button } from '../../components/ui/Button';
import { Icon } from '../../components/ui/Icon';
import { cn } from '../../lib/cn';
import { useI18n } from '../../i18n/react';
import { OPTIONAL_STEPS, STEPS, indexOfStep, type StepId } from './steps';

interface PrimaryAction {
  readonly label: string;
  readonly onClick: () => void;
  readonly busy?: boolean;
  /** `secondary` is the loading step's "continue in the background": nothing is finished yet. */
  readonly variant?: 'primary' | 'secondary';
  /** The arrow after the label; the last step has none. */
  readonly arrow?: boolean;
  /** A second way on, beside the primary action (the engine step's "Install … instead"). */
  readonly alternative?: { readonly label: string; readonly onClick: () => void; readonly disabled?: boolean };
}

/** On, or off with the reason said beside it: an off button never stands without its reason. */
export type PrimaryState = { readonly disabled?: false; readonly reason?: undefined } | { readonly disabled: true; readonly reason: string };

export type Primary = PrimaryAction & PrimaryState;

/** The state of a primary action: off with `reason` where there is one, on where it is `null`. */
export function offBecause(reason: string | null): PrimaryState {
  return reason === null ? {} : { disabled: true, reason };
}

interface StepShellProps {
  readonly step: StepId;
  /** Goes to `step` (a finished one). */
  readonly onGo: (step: StepId) => void;
  readonly onBack: () => void;
  readonly primary: Primary;
  /** The step's page: its heading, its lead and its content. */
  readonly children: ReactNode;
  /** Keeps the way back from being pressed (a step whose work is under way). */
  readonly backDisabled?: boolean;
  /** Room for a rail beside the step (the memory step's estimate); the others are one column. */
  readonly wide?: boolean;
  /**
   * The step the list marks as current when it is not `step`: a one-button setup that runs is drawn by the
   * recommendation but is the download and start of "Load".
   */
  readonly marker?: StepId;
}

function Steps({ step, marker, onGo }: { readonly step: StepId; readonly marker: StepId; readonly onGo: (step: StepId) => void }) {
  const { t } = useI18n();
  const current = indexOfStep(marker);
  return (
    <nav aria-label={t('wizard.steps.label')} className="border-r border-line px-5 py-7 max-[959px]:px-2 max-[959px]:py-5">
      <ol className="m-0 grid list-none gap-0.5 p-0">
        {STEPS.map((id, index) => {
          // On the recommendation the way skips the three steps after it: they are the by-hand way, never done.
          const optional = step === 'recommend' && OPTIONAL_STEPS.includes(id);
          const done = index < current && !optional;
          const here = index === current;
          const body = (
            <>
              <span
                aria-hidden="true"
                className={cn(
                  'grid size-[22px] place-items-center rounded-full border text-xs font-medium tabular-nums',
                  here ? 'border-primary bg-primary text-on-primary' : done ? 'border-transparent text-good' : 'border-line-strong text-fg-3',
                  optional && 'border-dashed',
                )}
              >
                {done ? <Icon icon={Check} size={14} /> : index + 1}
              </span>
              <span className="min-w-0 max-[959px]:sr-only">
                <b className={cn('block text-md leading-[22px] font-medium', here ? 'text-fg' : done ? 'text-fg-2' : 'text-fg-3')}>
                  {t(`wizard.steps.${id}.name`)}
                </b>
                <span className="block text-xs leading-[18px] text-fg-3">{optional ? t('wizard.steps.optional') : t(`wizard.steps.${id}.hint`)}</span>
              </span>
              {done ? <span className="sr-only">{t('wizard.steps.finished')}</span> : null}
            </>
          );
          const frame = cn(
            'grid w-full grid-cols-[24px_minmax(0,1fr)] items-start gap-x-3 rounded-md p-2.5 text-left max-[959px]:grid-cols-[22px] max-[959px]:justify-center max-[959px]:p-1.5',
            here && 'bg-surface-2 shadow-hi',
          );
          return (
            <li key={id}>
              {done ? (
                <button
                  type="button"
                  className={cn(frame, 'hover:bg-hover')}
                  onClick={() => {
                    onGo(id);
                  }}
                >
                  {body}
                </button>
              ) : (
                <div aria-current={here ? 'step' : undefined} className={frame}>
                  {body}
                </div>
              )}
            </li>
          );
        })}
      </ol>
    </nav>
  );
}

/** The window of the wizard around one step. */
export function StepShell({ step, onGo, onBack, primary, children, backDisabled = false, wide = false, marker = step }: StepShellProps) {
  const { t } = useI18n();
  const first = step === STEPS[0];
  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="grid min-h-0 flex-1 grid-cols-[280px_minmax(0,1fr)] max-[959px]:grid-cols-[56px_minmax(0,1fr)]">
        <Steps step={step} marker={marker} onGo={onGo} />
        <div className="min-h-0 overflow-auto">
          <div className={cn('px-12 pt-9 pb-10 max-[959px]:px-6 max-[959px]:pt-6 [@media(max-height:600px)]:pt-4', wide ? 'max-w-[1100px]' : 'max-w-[760px]')}>{children}</div>
        </div>
      </div>
      <footer className="flex h-16 flex-none items-center gap-2.5 border-t border-line pr-5 pl-7 max-[959px]:pl-4">
        <Button variant="ghost" size="lg" icon={ArrowLeft} disabled={first || backDisabled} onClick={onBack}>
          {t('wizard.back')}
        </Button>
        {step === 'recommend' ? null : <span className="text-xs text-fg-3">{t('wizard.stepOf', { step: indexOfStep(step) + 1, total: STEPS.length })}</span>}
        <span className="grow" />
        {primary.reason === undefined ? null : (
          <span id="wizard-reason" title={primary.reason} className="line-clamp-3 max-w-[44ch] text-right text-xs text-fg-3 max-[959px]:max-w-[24ch]">
            {primary.reason}
          </span>
        )}
        {primary.alternative === undefined ? null : (
          <Button variant="secondary" size="lg" disabled={primary.alternative.disabled === true} onClick={primary.alternative.onClick}>
            {primary.alternative.label}
          </Button>
        )}
        <Button
          variant={primary.variant ?? 'primary'}
          size="lg"
          busy={primary.busy}
          disabled={primary.disabled === true}
          aria-describedby={primary.reason === undefined ? undefined : 'wizard-reason'}
          onClick={primary.busy === true ? undefined : primary.onClick}
        >
          {primary.label}
          {primary.arrow === false ? null : <Icon icon={ArrowRight} />}
        </Button>
      </footer>
    </div>
  );
}

interface HeadProps {
  readonly title: string;
  readonly lead: string;
  /** A glyph beside the title (the last step's "ready"). */
  readonly glyph?: ReactNode;
  /** The lead is read by a screen reader only in a window too short for it (the recommendation, whose card needs the height). */
  readonly leadQuietWhenShort?: boolean;
}

/**
 * The heading and the lead of a step. A step replaces the one before it, so the focus goes to the
 * heading when it appears: a keyboard starts at the top of the new step and a screen reader says
 * which one it is.
 */
export function StepHead({ title, lead, glyph, leadQuietWhenShort = false }: HeadProps) {
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    heading.current?.focus({ preventScroll: true });
  }, []);
  return (
    <>
      <div className="flex items-center gap-3">
        {glyph}
        <h1 ref={heading} tabIndex={-1} className="m-0 text-xl font-semibold outline-none">
          {title}
        </h1>
      </div>
      <p className={cn('mt-1.5 mb-6 max-w-[64ch] text-fg-2', leadQuietWhenShort && '[@media(max-height:600px)]:sr-only')}>{lead}</p>
    </>
  );
}
