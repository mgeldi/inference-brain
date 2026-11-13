// The cards of the Models screen: three columns where the window has room, two below 1280 px,
// one in a narrow window. A card opens its model's page; the action in its corner does its own
// thing. Cards outside the viewport are not laid out (`content-visibility`), which keeps a catalog
// of a hundred and fifty smooth. An **archived** card is drawn muted, with the archive's line where
// the fit bar and the verdict would stand, and the menu of the archive's actions.
import { useAppState } from '../../app/AppContext';
import type { LiveState } from '../../app/liveState';
import { ModelCard } from '../../components/domain/ModelCard';
import { useI18n } from '../../i18n/react';
import { DownloadRow } from './DownloadRow';
import type { ModelItem } from './items';
import { RowActions } from './RowActions';
import { actionOf, archivedLine, barLabel, cardTagsOf, fileSizeText, measuredLineOf, plainNameOf, stateWords, verdictOf } from './words';

interface ModelCardsProps {
  readonly items: readonly ModelItem[];
  readonly live: LiveState;
  readonly markGb: number;
  readonly loading: ReadonlySet<string>;
  readonly onOpen: (item: ModelItem) => void;
  readonly onLoad: (item: ModelItem) => void;
  readonly onSetUp: (item: ModelItem) => void;
  readonly onCancel: (item: ModelItem) => void;
  readonly onRemove: (item: ModelItem) => void;
  readonly onSetDefault: (item: ModelItem) => void;
  readonly onArchive: (item: ModelItem) => void;
  readonly onDownloadAgain: (item: ModelItem) => void;
  readonly onChooseFile: (item: ModelItem) => void;
  readonly fallbackKey: () => string | null;
}

export function ModelCards({
  items,
  live,
  markGb,
  loading,
  onOpen,
  onLoad,
  onSetUp,
  onCancel,
  onRemove,
  onSetDefault,
  onArchive,
  onDownloadAgain,
  onChooseFile,
  fallbackKey,
}: ModelCardsProps) {
  const i18n = useI18n();
  const plain = useAppState((state) => (state.prefs?.mode ?? 'simple') === 'simple');
  // Two models of one name keep what tells them apart (the repo, the quant); the simple mode's
  // name of a row named after its file leaves its quant out (`plainNameOf`).
  const names = items.map((item) => (plain ? plainNameOf(item) : item.name));
  const twins = new Set(names.filter((name, at) => names.indexOf(name) !== at));
  return (
    <ul className="ib-model-cards m-0 grid list-none grid-cols-3 gap-4 p-0 max-[1279px]:grid-cols-2 max-[719px]:grid-cols-1">
      {items.map((item) => (
        <li key={item.key} data-archived={item.archived ? '' : undefined} className="min-w-0 [contain-intrinsic-size:auto_172px] [content-visibility:auto]">
          <ModelCard
            className="h-full"
            state={item.glyph}
            progress={item.download?.percent ?? undefined}
            name={plain && !twins.has(plainNameOf(item)) ? plainNameOf(item) : item.name}
            repo={plain && !twins.has(plainNameOf(item)) ? '' : item.repo}
            stateLabel={item.archived ? archivedLine(item, i18n) : stateWords(item, i18n)}
            archivedLine={item.archived ? archivedLine(item, i18n) : undefined}
            fit={{
              gpuGb: item.fit.gpuGb,
              ramGb: item.fit.ramGb,
              doesNotFit: item.fit.doesNotFit,
              markGb,
              label: barLabel(item, i18n),
            }}
            verdict={verdictOf(item, i18n, true)}
            sizeText={item.archived ? undefined : fileSizeText(item, i18n)}
            measured={measuredLineOf(item, i18n, plain)}
            tags={cardTagsOf(item, i18n, plain && !twins.has(plainNameOf(item)))}
            downloading={
              item.download === null ? undefined : (
                <DownloadRow
                  download={item.download}
                  name={item.name}
                  onCancel={() => {
                    onCancel(item);
                  }}
                />
              )
            }
            action={
              <RowActions
                item={item}
                action={actionOf(item, live)}
                busy={loading.has(item.key)}
                onLoad={onLoad}
                onSetUp={onSetUp}
                onRemove={onRemove}
                onSetDefault={onSetDefault}
                onArchive={onArchive}
                onDownloadAgain={onDownloadAgain}
                onChooseFile={onChooseFile}
                fallbackKey={fallbackKey}
              />
            }
            onOpen={() => {
              onOpen(item);
            }}
          />
        </li>
      ))}
    </ul>
  );
}
