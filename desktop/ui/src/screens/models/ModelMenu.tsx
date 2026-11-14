// The "more actions" menu of a model row: what can be done to the entry besides loading it: making it
// the default model (not offered for the one that is), archiving its card, and taking it out of the
// list. What cannot be done is shown, dimmed, with the reason under it, never left out (the same menu
// as an engine's row). The menu of an **archived** card is a different list: its model's data is gone,
// so it offers the three ways of the archive — ask the recorded origin again, choose a file, delete
// the card — and nothing that would start a model.
import { Ellipsis } from 'lucide-react';
import { DropdownMenu } from 'radix-ui';

import { IconButton } from '../../components/ui/Button';
import { MENU_ITEM, MENU_PANEL } from '../../components/ui/menuStyles';
import { cn } from '../../lib/cn';
import { useI18n } from '../../i18n/react';
import { BLOCK_LABEL, gateOf, type ArchiveGate } from './archive';
import type { ModelItem } from './items';
import { removeStateOf } from './remove';
import { canSetDefault } from './setDefault';
import { upgradeLabel, useOpenUpgrade } from '../recipes/UpgradeAction';

interface ModelMenuProps {
  readonly item: ModelItem;
  readonly onRemove: (item: ModelItem) => void;
  readonly onSetDefault: (item: ModelItem) => void;
  readonly onArchive: (item: ModelItem) => void;
  readonly onDownloadAgain: (item: ModelItem) => void;
  readonly onChooseFile: (item: ModelItem) => void;
  /** The fallback model's key: the reason the archive entry names, when it holds the row back. */
  readonly fallbackKey: () => string | null;
}

/** Finds the menu button of the row `key`: where the focus goes back to when the dialog opened from it closes. */
export function menuButtonOf(key: string): HTMLElement | null {
  return document.querySelector<HTMLElement>(`[data-model-menu="${CSS.escape(key)}"]`);
}

/** An entry that is held back: shown, dimmed, with its reason under it. */
function Held({ label, reason }: { readonly label: string; readonly reason: string }) {
  return (
    <span className="grid gap-0.5">
      <span className="opacity-(--ib-disabled-opacity)">{label}</span>
      <span className="max-w-[260px] text-xs leading-4 text-fg-3">{reason}</span>
    </span>
  );
}

/** The item that carries a dimmed label and its reason. */
const HELD_ITEM = cn(MENU_ITEM, 'h-auto items-start py-1.5 data-[disabled]:opacity-100');

/** The archive entry of a live row: chosen, or dimmed with the reason the service would answer. */
function ArchiveEntry({ item, gate, onArchive, label, reason }: { readonly item: ModelItem; readonly gate: ArchiveGate; readonly onArchive: (item: ModelItem) => void; readonly label: string; readonly reason: string }) {
  if (gate.can) {
    return (
      <DropdownMenu.Item
        onSelect={() => {
          onArchive(item);
        }}
        className={MENU_ITEM}
      >
        {label}
      </DropdownMenu.Item>
    );
  }
  return (
    <DropdownMenu.Item disabled className={HELD_ITEM}>
      <Held label={label} reason={reason} />
    </DropdownMenu.Item>
  );
}

/** The three actions of an archived card: the two ways back, and the way out. */
function ArchivedEntries({
  item,
  onDownloadAgain,
  onChooseFile,
  onRemove,
  labels,
}: {
  readonly item: ModelItem;
  readonly onDownloadAgain: (item: ModelItem) => void;
  readonly onChooseFile: (item: ModelItem) => void;
  readonly onRemove: (item: ModelItem) => void;
  readonly labels: { readonly download: string; readonly choose: string; readonly delete: string };
}) {
  return (
    <>
      {item.row.source === null ? null : (
        <DropdownMenu.Item
          onSelect={() => {
            onDownloadAgain(item);
          }}
          className={MENU_ITEM}
        >
          {labels.download}
        </DropdownMenu.Item>
      )}
      <DropdownMenu.Item
        onSelect={() => {
          onChooseFile(item);
        }}
        className={MENU_ITEM}
      >
        {labels.choose}
      </DropdownMenu.Item>
      <DropdownMenu.Item
        onSelect={() => {
          onRemove(item);
        }}
        className={MENU_ITEM}
      >
        {labels.delete}
      </DropdownMenu.Item>
    </>
  );
}

export function ModelMenu({ item, onRemove, onSetDefault, onArchive, onDownloadAgain, onChooseFile, fallbackKey }: ModelMenuProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const openUpgrade = useOpenUpgrade();
  const upgrade = item.upgrade ?? null;
  const held = removeStateOf(item).kind === 'loaded';
  const gate = gateOf(item, fallbackKey());
  return (
    <DropdownMenu.Root>
      <DropdownMenu.Trigger asChild>
        <IconButton icon={Ellipsis} label={t('models.menu.more', { model: item.name })} dense tip={false} data-model-menu={item.key} />
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content
          align="end"
          sideOffset={4}
          collisionPadding={8}
          className={cn(MENU_PANEL, 'z-(--ib-z-popover) min-w-[200px] data-[state=open]:animate-enter')}
        >
          {item.archived ? (
            <ArchivedEntries
              item={item}
              onDownloadAgain={onDownloadAgain}
              onChooseFile={onChooseFile}
              onRemove={onRemove}
              labels={{ download: t('models.archived.download'), choose: t('models.archived.choose'), delete: t('models.archived.delete') }}
            />
          ) : (
            <>
              {upgrade === null ? null : (
                <DropdownMenu.Item
                  onSelect={() => {
                    openUpgrade(upgrade);
                  }}
                  className={MENU_ITEM}
                >
                  {upgradeLabel(i18n, upgrade)}
                </DropdownMenu.Item>
              )}
              {canSetDefault(item) ? (
                <DropdownMenu.Item
                  onSelect={() => {
                    onSetDefault(item);
                  }}
                  className={MENU_ITEM}
                >
                  {t('models.default.action')}
                </DropdownMenu.Item>
              ) : null}
              <ArchiveEntry item={item} gate={gate} onArchive={onArchive} label={t('models.archive.action')} reason={gate.can ? '' : t(BLOCK_LABEL[gate.block])} />
              <DropdownMenu.Item
                disabled={held}
                onSelect={() => {
                  onRemove(item);
                }}
                className={cn(MENU_ITEM, held && 'h-auto items-start py-1.5 data-[disabled]:opacity-100')}
              >
                {held ? <Held label={t('models.remove.action')} reason={t('models.remove.reasonLoaded')} /> : t('models.remove.action')}
              </DropdownMenu.Item>
            </>
          )}
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}
