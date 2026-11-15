// What a model row offers at its right edge: the one action (load, a status, set up an engine) and the
// menu of the rest. Drawn the same in a card and in the list.
import type { ModelItem } from './items';
import { ModelMenu } from './ModelMenu';
import { RowActionView } from './RowActionView';
import type { RowAction } from './words';

interface RowActionsProps {
  readonly item: ModelItem;
  readonly action: RowAction;
  /** A load of this row has been sent and has not ended. */
  readonly busy: boolean;
  readonly onLoad: (item: ModelItem) => void;
  readonly onSetUp: (item: ModelItem) => void;
  readonly onRemove: (item: ModelItem) => void;
  readonly onSetDefault: (item: ModelItem) => void;
  readonly onArchive: (item: ModelItem) => void;
  readonly onDownloadAgain: (item: ModelItem) => void;
  readonly onChooseFile: (item: ModelItem) => void;
  readonly fallbackKey: () => string | null;
}

export function RowActions({ item, action, busy, onLoad, onSetUp, onRemove, onSetDefault, onArchive, onDownloadAgain, onChooseFile, fallbackKey }: RowActionsProps) {
  return (
    <span className="inline-flex items-center gap-1">
      <RowActionView item={item} action={action} busy={busy} onLoad={onLoad} onSetUp={onSetUp} onRemove={onRemove} />
      <ModelMenu
        item={item}
        onRemove={onRemove}
        onSetDefault={onSetDefault}
        onArchive={onArchive}
        onDownloadAgain={onDownloadAgain}
        onChooseFile={onChooseFile}
        fallbackKey={fallbackKey}
      />
    </span>
  );
}
