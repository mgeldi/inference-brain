import { Check, Info, TriangleAlert, X } from 'lucide-react';
import { Toast as Primitive } from 'radix-ui';
import { useEffect, useRef, useState } from 'react';
import type { ReactNode } from 'react';

import { cn } from '../../lib/cn';
import { useWindowHidden } from '../../lib/windowState';
import { StateGlyph } from '../state/StateGlyph';
import { Icon } from './Icon';
import { IconButton } from './Button';

export type ToastKind = 'neutral' | 'info' | 'good' | 'warn' | 'bad';

export interface ToastData {
  readonly id: string;
  readonly kind: ToastKind;
  readonly title: string;
  readonly description?: string;
  /** One ghost action ("Details", "View log"). */
  readonly action?: { readonly label: string; readonly onSelect: () => void };
  /** A refusal that changed nothing: it leaves after the hold like a good toast. */
  readonly passes?: boolean;
}

/**
 * Neutral, info and good toasts, and a refusal that changed nothing (`passes`), leave by themselves
 * after a hold that grows with their words (`holdMs`); warn and bad stay until dismissed. The
 * least hold is `--ib-hold-toast`.
 */
export const TOAST_HOLD_MS = 5000;
/** The longest hold of a toast that leaves by itself: a long one still goes. */
export const TOAST_HOLD_MAX_MS = 20_000;
/** The reading time of one character of the title and the description: about 14 a second. */
const MS_PER_CHARACTER = 70;

/**
 * How long a toast that leaves by itself stays, one rule for all of them: its title and description
 * read at about 14 characters a second, at least `TOAST_HOLD_MS` and at most
 * `TOAST_HOLD_MAX_MS`. Two sentences of a refusal (about 170 characters) stay about 12 s; a
 * five-second hold took them away before they were read (N5 of build A's acceptance). The timer
 * pauses while the pointer or the focus is on the toast and while the window is hidden.
 */
export function holdMs(toast: Pick<ToastData, 'title' | 'description'>): number {
  const characters = toast.title.length + (toast.description?.length ?? 0);
  return Math.min(TOAST_HOLD_MAX_MS, Math.max(TOAST_HOLD_MS, characters * MS_PER_CHARACTER));
}
/** At most this many show at once, newest on top. */
export const MAX_VISIBLE_TOASTS = 3;

export function dismissesItself(kind: ToastKind): boolean {
  return kind === 'neutral' || kind === 'info' || kind === 'good';
}

function KindMark({ kind }: { readonly kind: ToastKind }) {
  if (kind === 'good') return <StateGlyph name="ready" className="mt-0.5" />;
  if (kind === 'bad') return <StateGlyph name="failed" className="mt-0.5" />;
  if (kind === 'warn') return <Icon icon={TriangleAlert} className="mt-0.5 text-warn" />;
  return <Icon icon={kind === 'info' ? Info : Check} className="mt-0.5 text-fg-2" />;
}

/**
 * The app's own dismiss timer: it counts down only while the pointer is away, focus is outside and
 * the window is visible (the pause contract), and keeps what it has left when it pauses.
 */
function useDismissTimer(active: boolean, paused: boolean, hold: number, onElapsed: () => void): void {
  const left = useRef(hold);
  const callback = useRef(onElapsed);
  useEffect(() => {
    callback.current = onElapsed;
  });
  useEffect(() => {
    if (!active || paused) return undefined;
    const started = Date.now();
    const timer = window.setTimeout(() => {
      callback.current();
    }, left.current);
    return () => {
      window.clearTimeout(timer);
      left.current = Math.max(0, left.current - (Date.now() - started));
    };
  }, [active, paused]);
}

/** The classes of a toast: `surface-2`, radius 8, the pop shadow, padding 12, a 16 px mark column. */
export const TOAST_CLASS =
  'grid grid-cols-[16px_minmax(0,1fr)_auto] items-start gap-x-2.5 gap-y-1 rounded-lg bg-surface-2 p-3 shadow-pop';

const ACTION_CLASS =
  'inline-flex h-(--ib-h-sm) items-center rounded-md px-2.5 text-xs font-medium text-fg-2 transition-colors duration-(--ib-duration-fast) hover:bg-hover hover:text-fg active:bg-press';

interface ToastBodyProps {
  readonly toast: ToastData;
  readonly dismissLabel: string;
  /** Radix parts inside a live toast; plain elements in a static preview. */
  readonly live: boolean;
  readonly onDismiss?: () => void;
}

/** What is inside a toast: the mark, the words, one ghost action and the dismiss button. */
export function ToastBody({ toast, dismissLabel, live, onDismiss }: ToastBodyProps) {
  const Title = live ? Primitive.Title : 'b';
  const Description = live ? Primitive.Description : 'div';
  return (
    <>
      <KindMark kind={toast.kind} />
      <div>
        <Title className="block font-medium">{toast.title}</Title>
        {toast.description === undefined ? null : (
          <Description className="mt-0.5 text-xs leading-[18px] text-fg-2">{toast.description}</Description>
        )}
      </div>
      <div className="-mt-[3px] -mr-0.5 flex items-center gap-0.5">
        {toast.action === undefined ? null : live ? (
          <Primitive.Action altText={toast.action.label} asChild>
            <button type="button" onClick={toast.action.onSelect} className={ACTION_CLASS}>
              {toast.action.label}
            </button>
          </Primitive.Action>
        ) : (
          <button type="button" onClick={toast.action.onSelect} className={ACTION_CLASS}>
            {toast.action.label}
          </button>
        )}
        {live ? (
          <Primitive.Close asChild>
            <IconButton icon={X} label={dismissLabel} dense tip={false} />
          </Primitive.Close>
        ) : (
          <IconButton icon={X} label={dismissLabel} dense tip={false} onClick={onDismiss} />
        )}
      </div>
    </>
  );
}

/** A toast in the flow of the page, without the Radix machinery: the specimen draws its kinds with it. */
export function ToastPreview({ toast, dismissLabel }: { readonly toast: ToastData; readonly dismissLabel: string }) {
  return (
    <div role={toast.kind === 'bad' ? 'alert' : 'status'} className={TOAST_CLASS}>
      <ToastBody toast={toast} dismissLabel={dismissLabel} live={false} />
    </div>
  );
}

interface ToastItemProps {
  readonly toast: ToastData;
  readonly dismissLabel: string;
  readonly onDismiss: (id: string) => void;
}

function ToastItem({ toast, dismissLabel, onDismiss }: ToastItemProps) {
  const [engaged, setEngaged] = useState(false);
  const hidden = useWindowHidden();
  useDismissTimer(dismissesItself(toast.kind) || toast.passes === true, engaged || hidden, holdMs(toast), () => {
    onDismiss(toast.id);
  });
  return (
    <Primitive.Root
      duration={Infinity}
      type={toast.kind === 'bad' ? 'foreground' : 'background'}
      {...(toast.kind === 'bad' ? { role: 'alert' } : {})}
      onOpenChange={(open) => {
        if (!open) onDismiss(toast.id);
      }}
      onMouseEnter={() => {
        setEngaged(true);
      }}
      onMouseLeave={() => {
        setEngaged(false);
      }}
      onFocus={() => {
        setEngaged(true);
      }}
      onBlur={() => {
        setEngaged(false);
      }}
      className={cn(
        TOAST_CLASS,
        'data-[state=closed]:animate-[ib-fade-out_var(--ib-duration-fast)_var(--ib-ease-in)_forwards] data-[state=open]:animate-enter',
      )}
    >
      <ToastBody toast={toast} dismissLabel={dismissLabel} live />
    </Primitive.Root>
  );
}

interface ToasterProps {
  readonly toasts: readonly ToastData[];
  readonly onDismiss: (id: string) => void;
  readonly dismissLabel: string;
  /** The label of the notification region ("Notifications"). */
  readonly regionLabel: string;
  readonly className?: string;
}

/**
 * The toast region, bottom right, 360 px wide. It is controlled: the app's store owns the list,
 * and `toasts` is newest first. Radix mounts them in the order they came, so the stack is turned
 * over (`flex-col-reverse`): the oldest sits at the bottom edge and the newest on top.
 */
export function Toaster({ toasts, onDismiss, dismissLabel, regionLabel, className }: ToasterProps): ReactNode {
  return (
    <Primitive.Provider label={regionLabel} duration={Infinity}>
      {toasts.slice(0, MAX_VISIBLE_TOASTS).map((toast) => (
        <ToastItem key={toast.id} toast={toast} dismissLabel={dismissLabel} onDismiss={onDismiss} />
      ))}
      {/* The region's own name: Radix's default is "Notifications ({hotkey})", English in a German window. */}
      <Primitive.Viewport
        label={`${regionLabel} ({hotkey})`}
        className={cn(
          'fixed right-4 bottom-4 z-(--ib-z-toast) m-0 flex w-(--ib-toast-w) max-w-[calc(100vw-32px)] list-none flex-col-reverse gap-2 p-0 outline-none',
          className,
        )}
      />
    </Primitive.Provider>
  );
}
