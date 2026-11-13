// The same rows as a table: one line each, the fit bar at the same scale as on the cards. A narrow
// window gives up Context and Engine, then Size, then Format (`ROW_COLUMN_HIDING`); the header and
// the `<col>`s give them up with the cells. The name column takes what the others leave, and a
// name or a verdict that is longer than its room truncates with its tooltip.
import { shownQuant } from '../../lib/quant';
import type { LiveState } from '../../app/liveState';
import { ModelRow, ROW_COLUMN_HIDING, type ModelRowData } from '../../components/domain/ModelRow';
import { Cell, HeadCell, Table, TableFrame } from '../../components/ui/Table';
import { useI18n } from '../../i18n/react';
import { MIDDLE_DOT } from '../../lib/symbols';
import { Legend } from './Legend';
import type { ModelItem } from './items';
import { RowActions } from './RowActions';
import { actionOf, archivedLine, barLabel, contextText, defaultTagOf, engineOf, measuredLineOf, sizeText, stateWords, verdictOf } from './words';

interface ModelListProps {
  readonly items: readonly ModelItem[];
  readonly live: LiveState;
  readonly markGb: number;
  readonly loading: ReadonlySet<string>;
  readonly onOpen: (item: ModelItem) => void;
  readonly onLoad: (item: ModelItem) => void;
  readonly onSetUp: (item: ModelItem) => void;
  readonly onRemove: (item: ModelItem) => void;
  readonly onSetDefault: (item: ModelItem) => void;
  readonly onArchive: (item: ModelItem) => void;
  readonly onDownloadAgain: (item: ModelItem) => void;
  readonly onChooseFile: (item: ModelItem) => void;
  readonly fallbackKey: () => string | null;
}

/** One `<col>` per column, in the table's order; a hidden column hides with its cells. */
const COLUMNS = [
  { id: 'model', width: undefined, hide: undefined },
  // Room for a format as long as `MXFP4_MOE`; a longer one truncates with its tooltip (WIN-300).
  { id: 'format', width: '108px', hide: ROW_COLUMN_HIDING.quant },
  { id: 'size', width: '76px', hide: ROW_COLUMN_HIDING.size },
  { id: 'engine', width: '92px', hide: ROW_COLUMN_HIDING.engine },
  { id: 'placement', width: '124px', hide: undefined },
  { id: 'context', width: '60px', hide: ROW_COLUMN_HIDING.context },
  { id: 'verdict', width: '248px', hide: undefined },
  { id: 'action', width: '180px', hide: undefined },
] as const;

function rowOf(item: ModelItem, markGb: number, i18n: ReturnType<typeof useI18n>): ModelRowData {
  const line = measuredLineOf(item, i18n);
  const secondary = item.download === null ? item.repo : `${item.repo} ${MIDDLE_DOT} ${i18n.t('models.download.label')}`;
  const archived = item.archived;
  return {
    id: item.key,
    state: item.glyph,
    name: item.name,
    secondary,
    quant: shownQuant(item.row),
    sizeText: archived ? '' : (sizeText(item, i18n) ?? ''),
    engine: engineOf(item, i18n),
    fit: { gpuGb: item.fit.gpuGb, ramGb: item.fit.ramGb, doesNotFit: item.fit.doesNotFit, markGb, label: barLabel(item, i18n) },
    contextText: contextText(item.row.context, i18n),
    verdict: verdictOf(item, i18n),
    progress: item.download?.percent ?? undefined,
    stateLabel: archived ? archivedLine(item, i18n) : stateWords(item, i18n),
    tag: defaultTagOf(item, i18n),
    // The row has room for the averages and not for the sessions behind them: those stand in the tooltip.
    ...(line === undefined ? {} : { measured: { text: line.brief, hint: `${line.text} · ${line.hint}` } }),
    // The row of an archived card: the line of the archive in the Memory column, and no verdict.
    ...(archived ? { archivedLine: archivedLine(item, i18n), verdict: { tone: 'idle' as const, label: i18n.t('models.archived.tag') } } : {}),
  };
}

export function ModelList({ items, live, markGb, loading, onOpen, onLoad, onSetUp, onRemove, onSetDefault, onArchive, onDownloadAgain, onChooseFile, fallbackKey }: ModelListProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const heads = {
    model: t('models.list.model'),
    format: t('models.list.format'),
    size: t('models.list.size'),
    engine: t('models.list.engine'),
    placement: t('models.list.placement'),
    context: t('models.list.context'),
    verdict: t('models.list.verdict'),
    action: t('models.list.action'),
  } as const;
  return (
    <TableFrame>
      <Table aria-label={t('models.list.label')}>
        <colgroup>
          {COLUMNS.map((column) => (
            <col key={column.id} className={column.hide} style={column.width === undefined ? undefined : { width: column.width }} />
          ))}
        </colgroup>
        <thead>
          <tr>
            {COLUMNS.map((column) => (
              <HeadCell key={column.id} className={column.hide}>
                {column.id === 'action' ? <span className="sr-only">{heads.action}</span> : heads[column.id]}
              </HeadCell>
            ))}
          </tr>
        </thead>
        <tbody>
          {items.map((item) => (
            <ModelRow
              key={item.key}
              collapse
              model={rowOf(item, markGb, i18n)}
              onSelect={() => {
                onOpen(item);
              }}
              trailing={
                <Cell align="right">
                  <span className="relative z-1 inline-flex">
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
                  </span>
                </Cell>
              }
            />
          ))}
        </tbody>
      </Table>
      <Legend markGb={markGb} footer />
    </TableFrame>
  );
}
