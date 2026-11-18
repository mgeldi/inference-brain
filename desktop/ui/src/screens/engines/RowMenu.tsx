// The "more actions" menu of an installed build: go back to the version before, install the tested
// version again, copy the program's path, remove it. What cannot be done is shown, dimmed, with the
// reason under it, never left out. An engine of the owner's configuration is removed too (F13): its
// entry, never its files. The row stays enabled for it when models run on it — the service judges the
// whole configuration, more than this page lists — and its refusal lands in the dialog it opens.
import { Ellipsis } from 'lucide-react';
import { DropdownMenu } from 'radix-ui';
import type { ReactNode } from 'react';

import { IconButton } from '../../components/ui/Button';
import { MENU_ITEM, MENU_PANEL, MENU_SEPARATOR } from '../../components/ui/menuStyles';
import { cn } from '../../lib/cn';
import { useI18n } from '../../i18n/react';
import type { Build } from './model';
import { menuOf, removalOf } from './rowActions';

interface RowMenuProps {
  readonly build: Build;
  readonly name: string;
  readonly onRollback: (build: Build) => void;
  readonly onReinstall: (build: Build) => void;
  readonly onCopyPath: (build: Build) => void;
  readonly onRemove: (build: Build) => void;
}

function Entry({ label, reason, onSelect }: { readonly label: string; readonly reason?: ReactNode; readonly onSelect: () => void }) {
  const blocked = reason !== undefined;
  return (
    <DropdownMenu.Item
      disabled={blocked}
      onSelect={onSelect}
      className={cn(MENU_ITEM, blocked && 'h-auto items-start py-1.5 data-[disabled]:opacity-100')}
    >
      {blocked ? (
        <span className="grid gap-0.5">
          <span className="opacity-(--ib-disabled-opacity)">{label}</span>
          <span className="max-w-[260px] text-xs leading-4 text-fg-3">{reason}</span>
        </span>
      ) : (
        label
      )}
    </DropdownMenu.Item>
  );
}

export function RowMenu({ build, name, onRollback, onReinstall, onCopyPath, onRemove }: RowMenuProps) {
  const { t, tn } = useI18n();
  const state = menuOf(build);
  const removal = removalOf(build);
  const rollbackReason =
    state.rollback === 'ready' ? undefined : state.rollback === 'adopted' ? t('engines.reason.rollbackAdopted') : t('engines.reason.rollbackNone');
  return (
    <DropdownMenu.Root>
      <DropdownMenu.Trigger asChild>
        <IconButton icon={Ellipsis} label={t('engines.action.more', { name })} dense tip={false} />
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content
          align="end"
          sideOffset={4}
          collisionPadding={8}
          className={cn(MENU_PANEL, 'z-(--ib-z-popover) min-w-[232px] data-[state=open]:animate-enter')}
        >
          {build.incompatibleGpu ? null : <Entry
            label={state.rollback === 'ready' ? t('engines.action.rollback', { version: build.previous ?? '' }) : t('engines.action.rollbackIdle')}
            reason={rollbackReason}
            onSelect={() => {
              onRollback(build);
            }}
          />}
          {state.managed && !build.incompatibleGpu ? (
            <Entry
              label={t('engines.action.reinstall')}
              onSelect={() => {
                onReinstall(build);
              }}
            />
          ) : null}
          <Entry
            label={t('engines.action.copyPath')}
            onSelect={() => {
              onCopyPath(build);
            }}
          />
          <DropdownMenu.Separator className={MENU_SEPARATOR} />
          <Entry
            label={t(removal.label)}
            reason={removal.reason === null ? undefined : tn(removal.reason, state.inUseBy)}
            onSelect={() => {
              onRemove(build);
            }}
          />
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}
