import { X } from 'lucide-react';
import { Dialog as Primitive } from 'radix-ui';
import type { ComponentProps, ReactNode } from 'react';

import { cn } from '../../lib/cn';
import { IconButton } from './Button';

/** The side panel is a Radix Dialog from the right edge; Esc, the close button or a click on the dimmed list closes it. */
export const Sheet = Primitive.Root;
export const SheetTrigger = Primitive.Trigger;
export const SheetClose = Primitive.Close;

/**
 * The look of the side panel, apart from the Radix wrapper: `panel`, a strong hairline on the left
 * edge, the drawer shadow, and the header / tabs / body / footer rows. The specimen draws it in
 * place with this; the app mounts it through `SheetContent`.
 */
export function SheetSurface({ className, ...rest }: ComponentProps<'aside'>) {
  return (
    <aside
      {...rest}
      className={cn(
        'relative z-1 grid min-w-0 grid-rows-[auto_auto_1fr_auto] border-l border-line-strong bg-panel shadow-drawer',
        className,
      )}
    />
  );
}

/** The title: 16 / 600. The dialog wraps it in `Dialog.Title`, the inline specimen in an `h2`. */
export const SHEET_TITLE_CLASS = 'm-0 text-lg font-semibold';

interface SheetHeaderProps {
  /** The title element (see SHEET_TITLE_CLASS). */
  readonly title: ReactNode;
  /** The identifier in mono `fg-3`. */
  readonly identifier?: ReactNode;
  /** Tags, engine badge and status pill, 10 px below. */
  readonly chips?: ReactNode;
  /** The close button. */
  readonly close: ReactNode;
}

/** Padding 20 20 16; the close button sits top right. */
export function SheetHeader({ title, identifier, chips, close }: SheetHeaderProps) {
  return (
    <div className="grid grid-cols-[minmax(0,1fr)_auto] gap-x-3 gap-y-1 px-5 pt-5 pb-4">
      {title}
      <div className="col-2 row-[1/3]">{close}</div>
      {identifier === undefined ? null : <span className="col-1 font-mono text-code text-fg-3">{identifier}</span>}
      {chips === undefined ? null : <div className="col-span-full mt-2.5 flex flex-wrap gap-1.5">{chips}</div>}
    </div>
  );
}

/** Scrolls; sections 24 apart. */
export function SheetBody({ className, ...rest }: ComponentProps<'div'>) {
  return <div {...rest} className={cn('grid content-start gap-6 overflow-y-auto px-5 pt-5 pb-7', className)} />;
}

interface SheetFooterProps extends ComponentProps<'div'> {
  /** The consequence on the left; when blocked it is the reason, with the failed glyph. */
  readonly summary?: ReactNode;
}

/** Sticky, `panel`, a hairline above; actions right. A blocked footer disables the primary, it does not remove it. */
export function SheetFooter({ summary, className, children, ...rest }: SheetFooterProps) {
  return (
    <div {...rest} className={cn('flex items-center gap-2.5 border-t border-line bg-panel px-5 py-3', className)}>
      {summary === undefined ? null : <div className="flex min-w-0 items-center gap-2 text-fg-2">{summary}</div>}
      <div className="ml-auto flex gap-1.5">{children}</div>
    </div>
  );
}

interface SheetContentProps {
  /** The panel's name, which is also the title the dialog announces. */
  readonly title: string;
  readonly identifier?: ReactNode;
  readonly chips?: ReactNode;
  readonly closeLabel: string;
  /** Where the panel mounts; default is the document body. */
  readonly container?: HTMLElement | null;
  /** Tabs (Simple / Expert) go here, between the header and the body. */
  readonly tabs?: ReactNode;
  readonly footer?: ReactNode;
  /** Where the focus goes when the panel closes. A panel opened by a plain button has no Radix trigger to return to, so its opener says. */
  readonly onCloseAutoFocus?: (event: Event) => void;
  readonly children: ReactNode;
}

/**
 * Under the top bar (48 px plus the 8 px inset), 560 px wide (`min(560px, 100% - 48px)` when
 * compact), the list behind dimmed and inert. Slides in 220 ms ease-out and out 160 ms ease-in.
 */
export function SheetContent({ title, identifier, chips, closeLabel, container, tabs, footer, onCloseAutoFocus, children }: SheetContentProps) {
  return (
    <Primitive.Portal container={container}>
      <Primitive.Overlay className="fixed top-[calc(var(--ib-panel-inset)+var(--ib-topbar-h))] right-(--ib-panel-inset) bottom-(--ib-panel-inset) left-(--ib-sidebar-w) z-(--ib-z-dimmer) rounded-br-xl bg-dimmer data-[state=closed]:animate-[ib-fade-out_var(--ib-duration-exit)_var(--ib-ease-in)_forwards]" />
      <Primitive.Content
        aria-describedby={undefined}
        onCloseAutoFocus={onCloseAutoFocus}
        className="fixed top-[calc(var(--ib-panel-inset)+var(--ib-topbar-h))] right-(--ib-panel-inset) bottom-(--ib-panel-inset) z-(--ib-z-drawer) w-[min(var(--ib-drawer-w),calc(100%-48px))] overflow-hidden rounded-br-xl outline-none data-[state=closed]:animate-[ib-drawer-out_var(--ib-duration-exit)_var(--ib-ease-in)_forwards] data-[state=open]:animate-drawer-in"
      >
        <SheetSurface className="h-full">
          <SheetHeader
            title={<Primitive.Title className={SHEET_TITLE_CLASS}>{title}</Primitive.Title>}
            identifier={identifier}
            chips={chips}
            close={
              <Primitive.Close asChild>
                <IconButton icon={X} label={closeLabel} tip={false} />
              </Primitive.Close>
            }
          />
          {tabs ?? <div />}
          <SheetBody>{children}</SheetBody>
          {footer ?? <div />}
        </SheetSurface>
      </Primitive.Content>
    </Primitive.Portal>
  );
}
