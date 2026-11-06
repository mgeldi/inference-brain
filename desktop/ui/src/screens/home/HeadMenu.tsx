// The "more actions" menu of the start page: the entries a state offers beyond the buttons beside
// it, with the switch to the fallback model naming that model and saying when it already runs. The
// page head draws the entries it has always drawn; the strip of the running model adds the switch
// to the list of models, whose list opens on the model's name.
import { ArrowLeftRight, Ellipsis, FolderOpen, LifeBuoy, RotateCcw, Square } from 'lucide-react';
import type { LucideIcon } from 'lucide-react';
import { DropdownMenu } from 'radix-ui';

import { IconButton } from '../../components/ui/Button';
import { Icon } from '../../components/ui/Icon';
import { MENU_ITEM, MENU_PANEL } from '../../components/ui/menuStyles';
import { cn } from '../../lib/cn';
import { useI18n } from '../../i18n/react';
import type { MessageKey } from '../../i18n';
import type { FallbackOffer } from './fallback';
import type { HeadHandlers, PlainHandler } from './HomeHead';
import type { MoreEntry } from './headModel';
import type { ActionName } from './useHomeActions';

const SPECS: Readonly<Record<MoreEntry, { readonly label: MessageKey; readonly icon: LucideIcon }>> = {
  stop: { label: 'home.head.stopModel', icon: Square },
  restart: { label: 'home.head.restartModel', icon: RotateCcw },
  fallback: { label: 'home.head.fallbackModel', icon: LifeBuoy },
  logs: { label: 'home.head.openLogs', icon: FolderOpen },
  switch: { label: 'home.head.switchModel', icon: ArrowLeftRight },
};

/** The entries that are a plain call of the page; the switch opens a list, the fallback names a model. */
const HANDLER: Readonly<Record<Exclude<MoreEntry, 'switch' | 'fallback'>, PlainHandler>> = {
  stop: 'onStop',
  restart: 'onRestart',
  logs: 'onLogs',
};

interface HeadMenuProps {
  readonly entries: readonly MoreEntry[];
  readonly handlers: HeadHandlers;
  /** The action whose call has not answered yet. */
  readonly pending: ActionName | null;
  /** The switch to the fallback model, when the menu holds it: which model, and whether it runs. */
  readonly fallback: FallbackOffer | null;
  /** Opens the list of the models that can start. Without it the menu holds no switch entry. */
  readonly onSwitch?: () => void;
}

/** The "more actions" menu of the start page. */
export function HeadMenu({ entries, handlers, pending, fallback, onSwitch }: HeadMenuProps) {
  const { t, dynamic } = useI18n();
  if (entries.length === 0) return null;
  return (
    <DropdownMenu.Root modal={false}>
      <DropdownMenu.Trigger asChild>
        <IconButton icon={Ellipsis} label={t('home.head.more')} />
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content
          align="end"
          sideOffset={4}
          collisionPadding={8}
          className={cn(MENU_PANEL, 'z-(--ib-z-popover) min-w-[200px] data-[state=open]:animate-enter')}
        >
          {entries.map((entry) => {
            const spec = SPECS[entry];
            const offer = entry === 'fallback' ? fallback : null;
            const already = offer?.active === true;
            const disabled = entry === 'switch' ? onSwitch === undefined || pending !== null : offer !== null && (already || pending !== null);
            return (
              <DropdownMenu.Item
                key={entry}
                className={cn(MENU_ITEM, already && 'h-auto items-start py-1.5 data-[disabled]:opacity-100')}
                disabled={disabled}
                onSelect={entry === 'switch' ? onSwitch : entry === 'fallback' ? handlers.onFallback : handlers[HANDLER[entry]]}
              >
                <Icon icon={spec.icon} size={14} className={cn('text-fg-2', already && 'mt-0.5 opacity-(--ib-disabled-opacity)')} />
                {already ? (
                  <span className="grid gap-0.5">
                    <span className="opacity-(--ib-disabled-opacity)">{dynamic(spec.label, { model: offer.name })}</span>
                    <span className="text-xs leading-4 text-fg-3">{t('home.head.fallbackActive')}</span>
                  </span>
                ) : (
                  dynamic(spec.label, offer === null ? undefined : { model: offer.name })
                )}
              </DropdownMenu.Item>
            );
          })}
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}
