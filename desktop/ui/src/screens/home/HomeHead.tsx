// The page head of the start page: the model's name, one line of state with at most three facts,
// and the actions the state offers. The buttons are bound here to what they do; which ones a state
// offers is `headModel.ts`. The states the strip of the running model covers (`stripModel.ts`) draw
// no head: the row shows the same name, the same state and the same actions.
import { ArrowLeftRight, FolderOpen, Play, RotateCcw, Rocket } from 'lucide-react';
import type { LucideIcon } from 'lucide-react';
import { useRef } from 'react';
import type { ReactNode } from 'react';

import { ModelPicker } from '../../components/domain/ModelPicker';
import { StateLine } from '../../components/state/StateLine';
import { Button, type ButtonVariant } from '../../components/ui/Button';
import { Note } from '../../components/ui/Note';
import { useI18n } from '../../i18n/react';
import { usePickerModels } from '../models/usePicker';
import { FaultActions } from '../models/RowActionView';
import { HeadMenu } from './HeadMenu';
import type { HeadAction, HeadModel } from './headModel';
import type { ActionName } from './useHomeActions';

/** What the head's buttons do; each is wired by `Home`, and only the ones a state offers need one. */
export interface HeadHandlers {
  /** A model was chosen in the list "Switch model" and "Choose a model" open: the page starts it. `opener` is the button. */
  readonly onPick?: (model: string, opener: HTMLElement | null) => void;
  readonly onWake?: () => void;
  readonly onStart?: () => void;
  readonly onRetry?: () => void;
  readonly onCancel?: () => void;
  readonly onTakeBack?: () => void;
  readonly onStartAgain?: () => void;
  readonly onSetUp?: () => void;
  readonly onLogs?: () => void;
  readonly onStop?: () => void;
  readonly onRestart?: () => void;
  readonly onFallback?: () => void;
}

/** The handlers that are a plain call, with nothing chosen. */
export type PlainHandler = Exclude<keyof HeadHandlers, 'onPick'>;

/** Every label of a head or strip action: none of them takes a placeholder, so one `t` call fits all. */
export type ActionLabel =
  | 'home.head.switchModel'
  | 'home.head.wake'
  | 'home.head.start'
  | 'home.head.retry'
  | 'home.head.cancelLoading'
  | 'home.head.takeBack'
  | 'home.head.startAgain'
  | 'home.head.setUp'
  | 'home.head.chooseModel'
  | 'home.head.openLogs';

interface Spec {
  readonly label: ActionLabel;
  readonly icon?: LucideIcon;
  readonly pending?: ActionName;
}

const SPECS: Readonly<Record<HeadAction, Spec>> = {
  switch: { label: 'home.head.switchModel', icon: ArrowLeftRight, pending: 'switch' },
  wake: { label: 'home.head.wake', icon: Play, pending: 'start' },
  start: { label: 'home.head.start', icon: Play, pending: 'start' },
  retry: { label: 'home.head.retry', icon: RotateCcw, pending: 'start' },
  cancel: { label: 'home.head.cancelLoading', pending: 'stop' },
  takeBack: { label: 'home.head.takeBack', icon: RotateCcw, pending: 'takeBack' },
  startAgain: { label: 'home.head.startAgain', icon: Play, pending: 'daemon' },
  setUp: { label: 'home.head.setUp', icon: Rocket },
  chooseModel: { label: 'home.head.chooseModel', icon: ArrowLeftRight, pending: 'switch' },
  logs: { label: 'home.head.openLogs', icon: FolderOpen },
};

/** The buttons that open the list of models instead of calling a handler of their own. */
type PickAction = 'switch' | 'chooseModel';

/** The action behind every button of the head and the strip, and the handler that runs it. */
export const ACTION_HANDLER: Readonly<Record<Exclude<HeadAction, PickAction>, PlainHandler>> = {
  wake: 'onWake',
  start: 'onStart',
  retry: 'onRetry',
  cancel: 'onCancel',
  takeBack: 'onTakeBack',
  startAgain: 'onStartAgain',
  setUp: 'onSetUp',
  logs: 'onLogs',
};

/** The words and the icon of one action, for the head and the strip of the running model alike. */
export const actionSpec = (action: HeadAction): Spec => SPECS[action];

interface PickButtonProps {
  readonly spec: Spec;
  readonly variant: ButtonVariant;
  /** The model the state is about; it is marked in the list. */
  readonly current: string;
  /** The action whose call has not answered yet. */
  readonly pending: ActionName | null;
  readonly onPick: HeadHandlers['onPick'];
}

/** "Switch model" and "Choose a model": the button opens the list of the models that can start, and a choice starts it. */
function PickButton({ spec, variant, current, pending, onPick }: PickButtonProps) {
  const { t } = useI18n();
  const picker = usePickerModels('start');
  const button = useRef<HTMLButtonElement>(null);
  const name = t(spec.label);
  const busy = pending === spec.pending;
  return (
    <ModelPicker
      label={name}
      options={picker.options}
      words={picker.words}
      value={current}
      align="end"
      disabled={pending !== null || onPick === undefined}
      onValueChange={(model) => {
        onPick?.(model, button.current);
      }}
      trigger={
        <Button ref={button} variant={variant} icon={spec.icon} busy={busy} disabled={(pending !== null && !busy) || onPick === undefined}>
          {name}
        </Button>
      }
    />
  );
}

function variantOf(action: HeadAction, head: HeadModel): ButtonVariant {
  if (head.primary === action) return 'primary';
  // Next to the primary action everything else is quiet; alone, an action is the page's one visible choice.
  return action === 'logs' || head.primary !== null ? 'ghost' : 'secondary';
}

interface HomeHeadProps {
  readonly head: HeadModel;
  readonly handlers: HeadHandlers;
  readonly pending: ActionName | null;
  /** The key of the model the page is about, or `''` when there is none. */
  readonly current?: string;
  /** A line under the head: the words of a failed action. */
  readonly children?: ReactNode;
}

/**
 * The fault of the model a start would load under the strip of the running model, which takes the
 * place of the page head in every state that is about a model: its sentence and its ways out, as
 * the page head shows them (N3: a faulted default that was stopped on purpose showed neither).
 */
export function StripFault({ head }: { readonly head: HeadModel }) {
  if (head.fault === null) return null;
  return (
    <div data-strip-fault="" className="grid max-w-[72ch] justify-items-start gap-2">
      {head.secondary === null ? null : <Note tone="warn">{head.secondary}</Note>}
      <FaultActions modelKey={head.fault.key} name={head.fault.name} fault={head.fault.fault} />
    </div>
  );
}

/** The head of the start page. */
export function HomeHead({ head, handlers, pending, current = '', children }: HomeHeadProps) {
  const { t } = useI18n();
  return (
    <header className="mb-6">
      <div className="flex items-start gap-4 max-[699px]:flex-wrap">
        <div className="min-w-0 flex-1">
          <h1 className="m-0 text-xl font-semibold [overflow-wrap:anywhere]">{head.title}</h1>
          <StateLine className="mt-1" state={head.glyph} label={head.label} facts={head.facts} />
          {head.secondary === null ? null : (
            <p data-head-secondary="" className="m-0 mt-1 text-fg-3 [overflow-wrap:anywhere]">
              {head.secondary}
            </p>
          )}
          {head.fault === null ? null : (
            <div className="mt-2">
              <FaultActions modelKey={head.fault.key} name={head.fault.name} fault={head.fault.fault} />
            </div>
          )}
        </div>
        <div className="ml-auto flex flex-none items-center gap-1.5">
          {head.actions.map((action) => {
            const spec = SPECS[action];
            if (action === 'switch' || action === 'chooseModel') {
              return (
                <PickButton key={action} spec={spec} variant={variantOf(action, head)} current={current} pending={pending} onPick={handlers.onPick} />
              );
            }
            const busy = spec.pending !== undefined && pending === spec.pending;
            return (
              <Button
                key={action}
                variant={variantOf(action, head)}
                icon={spec.icon}
                busy={busy}
                disabled={pending !== null && !busy}
                onClick={busy ? undefined : handlers[ACTION_HANDLER[action]]}
              >
                {t(spec.label)}
              </Button>
            );
          })}
          <HeadMenu entries={head.more} handlers={handlers} pending={pending} fallback={head.fallback} />
        </div>
      </div>
      {children}
    </header>
  );
}
