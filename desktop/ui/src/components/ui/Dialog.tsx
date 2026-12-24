import { X } from 'lucide-react';
import { Dialog as Primitive } from 'radix-ui';
import type { ComponentProps, ReactNode } from 'react';

import { cn } from '../../lib/cn';
import { IconButton } from './Button';

/** Radix Dialog: modal, focus is trapped inside and returns to the opener when it closes. */
export const Dialog = Primitive.Root;
export const DialogTrigger = Primitive.Trigger;
export const DialogClose = Primitive.Close;

interface DialogContentProps {
  /** The dialog's name: the title, 16 / 600. */
  readonly title: string;
  /** One sentence under the title; also the accessible description. */
  readonly description?: string;
  /** An icon left of the title (a warning on a decision that can go wrong). */
  readonly icon?: ReactNode;
  /** The accessible name of the close button; without it there is no close button and Esc and Cancel close the dialog. */
  readonly closeLabel?: string;
  /** Where focus goes when the dialog closes, for a dialog that has no `DialogTrigger` to return to. */
  readonly onCloseAutoFocus?: (event: Event) => void;
  readonly children: ReactNode;
  readonly className?: string;
}

/**
 * A protected decision, 120 px from the top, under a scrim (no blur). The sections are the
 * `DialogBody` and the `DialogFooter`; the footer carries the summary left and the actions right.
 */
export function DialogContent({ title, description, icon, closeLabel, onCloseAutoFocus, children, className }: DialogContentProps) {
  return (
    <Primitive.Portal>
      <Primitive.Overlay className="fixed inset-0 z-(--ib-z-scrim) bg-scrim data-[state=closed]:animate-[ib-fade-out_var(--ib-duration-exit)_var(--ib-ease-in)_forwards]" />
      <Primitive.Content
        {...(description === undefined ? { 'aria-describedby': undefined } : {})}
        onCloseAutoFocus={onCloseAutoFocus}
        className={cn(
          'fixed top-[120px] left-1/2 z-(--ib-z-scrim) w-[min(600px,calc(100vw-32px))] max-h-[calc(100vh-152px)] -translate-x-1/2 overflow-y-auto rounded-xl bg-panel shadow-pop outline-none data-[state=closed]:animate-[ib-leave_var(--ib-duration-exit)_var(--ib-ease-in)_forwards] data-[state=open]:animate-enter',
          className,
        )}
      >
        <div className="flex items-start gap-3 px-5 pt-5">
          {icon === undefined ? null : <span className="mt-0.5 flex-none">{icon}</span>}
          <div className="min-w-0 flex-1">
            <Primitive.Title className="m-0 text-lg font-semibold">{title}</Primitive.Title>
            {description === undefined ? null : (
              <Primitive.Description className="mt-1 mb-0 text-fg-2">{description}</Primitive.Description>
            )}
          </div>
          {closeLabel === undefined ? null : (
            <Primitive.Close asChild>
              <IconButton icon={X} label={closeLabel} dense tip={false} />
            </Primitive.Close>
          )}
        </div>
        {children}
      </Primitive.Content>
    </Primitive.Portal>
  );
}

interface DialogWindowProps {
  readonly title: string;
  readonly closeLabel: string;
  readonly onCloseAutoFocus?: (event: Event) => void;
  /** Esc: `preventDefault` keeps the window open. */
  readonly onEscapeKeyDown?: (event: KeyboardEvent) => void;
  /** A `DialogWindowBody` and a footer. */
  readonly children: ReactNode;
}

/** A task of its own in the middle of the window: large, with the title and the footer in place and only the body scrolling. */
export function DialogWindow({ title, closeLabel, onCloseAutoFocus, onEscapeKeyDown, children }: DialogWindowProps) {
  return (
    <Primitive.Portal>
      <Primitive.Overlay className="fixed inset-0 z-(--ib-z-scrim) bg-scrim data-[state=closed]:animate-[ib-fade-out_var(--ib-duration-exit)_var(--ib-ease-in)_forwards]" />
      <Primitive.Content
        aria-describedby={undefined}
        onCloseAutoFocus={onCloseAutoFocus}
        onEscapeKeyDown={onEscapeKeyDown}
        className="fixed inset-0 z-(--ib-z-scrim) m-auto flex h-[min(760px,calc(100vh-32px))] w-[min(1040px,calc(100vw-32px))] flex-col overflow-hidden rounded-xl bg-panel shadow-pop outline-none data-[state=closed]:animate-[ib-fade-out_var(--ib-duration-exit)_var(--ib-ease-in)_forwards] data-[state=open]:animate-enter max-sm:h-[calc(100vh-16px)] max-sm:w-[calc(100vw-16px)]"
      >
        <div className="flex flex-none items-center gap-3 border-b border-line px-5 py-3.5">
          <Primitive.Title className="m-0 min-w-0 flex-1 text-lg font-semibold">{title}</Primitive.Title>
          <Primitive.Close asChild>
            <IconButton icon={X} label={closeLabel} dense tip={false} />
          </Primitive.Close>
        </div>
        {children}
      </Primitive.Content>
    </Primitive.Portal>
  );
}

export function DialogWindowBody({ className, ...rest }: ComponentProps<'div'>) {
  return <div {...rest} className={cn('grid min-h-0 flex-1 content-start gap-5 overflow-y-auto px-5 pt-5 pb-7', className)} />;
}

export function DialogBody({ className, ...rest }: ComponentProps<'div'>) {
  return <div {...rest} className={cn('grid gap-4 p-5', className)} />;
}

interface DialogFooterProps extends ComponentProps<'div'> {
  /** The consequence, 12 `fg-3`, pushed left ("Measured 14:31"). */
  readonly summary?: ReactNode;
}

export function DialogFooter({ summary, className, children, ...rest }: DialogFooterProps) {
  return (
    <div {...rest} className={cn('flex items-center gap-1.5 border-t border-line px-5 py-3', className)}>
      {summary === undefined ? null : <span className="mr-auto text-xs text-fg-3">{summary}</span>}
      {children}
    </div>
  );
}
