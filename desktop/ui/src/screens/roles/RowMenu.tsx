// The "more actions" menu of a role: edit it, copy its name, clear it. Clearing asks first (the
// screen opens the dialog); the menu only says which role is meant.
import { Ellipsis } from 'lucide-react';
import { DropdownMenu } from 'radix-ui';

import { IconButton } from '../../components/ui/Button';
import { MENU_ITEM, MENU_PANEL, MENU_SEPARATOR } from '../../components/ui/menuStyles';
import { cn } from '../../lib/cn';
import { useI18n } from '../../i18n/react';

export interface RowActions {
  readonly onEdit: (name: string) => void;
  readonly onCopyName: (name: string) => void;
  readonly onClear: (name: string) => void;
}

interface RowMenuProps extends RowActions {
  readonly name: string;
  readonly disabled: boolean;
}

export function RowMenu({ name, disabled, onEdit, onCopyName, onClear }: RowMenuProps) {
  const { t } = useI18n();
  return (
    <DropdownMenu.Root>
      <DropdownMenu.Trigger asChild>
        <IconButton icon={Ellipsis} label={t('roles.row.actions', { name })} dense tip={false} />
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content
          align="end"
          sideOffset={4}
          collisionPadding={8}
          className={cn(MENU_PANEL, 'z-(--ib-z-popover) min-w-[200px] data-[state=open]:animate-enter')}
        >
          <DropdownMenu.Item
            className={MENU_ITEM}
            onSelect={() => {
              onEdit(name);
            }}
          >
            {t('roles.row.edit')}
          </DropdownMenu.Item>
          <DropdownMenu.Item
            className={MENU_ITEM}
            onSelect={() => {
              onCopyName(name);
            }}
          >
            {t('roles.row.copyName')}
          </DropdownMenu.Item>
          <DropdownMenu.Separator className={MENU_SEPARATOR} />
          <DropdownMenu.Item
            disabled={disabled}
            className={cn(MENU_ITEM, 'text-bad-fg')}
            onSelect={() => {
              onClear(name);
            }}
          >
            {t('roles.row.clear')}
          </DropdownMenu.Item>
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}
