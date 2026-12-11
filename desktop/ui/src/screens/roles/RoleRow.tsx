// One row of the table: the role's name (the one focusable element, stretched over the row so that
// the whole row selects), the model it names with the mode and the state the model is in, what a
// request to the role costs, the requests it got today and the row's menu.
import { TriangleAlert } from 'lucide-react';

import { Icon } from '../../components/ui/Icon';
import { StateGlyph } from '../../components/state/StateGlyph';
import { Cell, Row } from '../../components/ui/Table';
import { useI18n } from '../../i18n/react';
import { EN_DASH } from '../../lib/symbols';
import type { Cost, RoleView } from './model';
import { RowMenu, type RowActions } from './RowMenu';
import { costWords, modelLine } from './words';

interface RoleRowProps extends RowActions {
  readonly view: RoleView;
  readonly selected: boolean;
  /** The requests the role got today; `null` when the daemon does not count them. */
  readonly today: number | null;
  readonly onSelect: (name: string) => void;
  readonly disabled: boolean;
}

const CURRENT_GLYPHS = { ready: 'ready', waiting: 'loading', sleeping: 'sleeping' } as const;

/** The mark before a cost: a state glyph, or the warning for a restart. */
function CostMark({ cost }: { readonly cost: Cost }) {
  switch (cost.kind) {
    case 'immediate':
    case 'ownPort':
      return <StateGlyph name="ready" className="mt-px" />;
    case 'restart':
      return <Icon icon={TriangleAlert} size={16} className="mt-px text-warn" />;
    case 'waiting':
      return <StateGlyph name="loading" className="mt-px" />;
    case 'wake':
      return <StateGlyph name="sleeping" className="mt-px" />;
    case 'unusable':
      return <StateGlyph name="none" className="mt-px" />;
    case 'current':
      return <StateGlyph name={CURRENT_GLYPHS[cost.state]} className="mt-px" />;
    default:
      return <StateGlyph name="loading" still className="mt-px" />;
  }
}

export function RoleRow({ view, selected, today, onSelect, onEdit, onCopyName, onClear, disabled }: RoleRowProps) {
  const i18n = useI18n();
  const { t, format } = i18n;
  const { role } = view;
  const cost = costWords(view.cost, i18n);
  const line = modelLine(view, i18n);
  return (
    <Row selected={selected} data-row={role.name}>
      <Cell className="py-2">
        <button
          type="button"
          aria-current={selected ? 'true' : undefined}
          onClick={() => {
            onSelect(role.name);
          }}
          title={role.name}
          className="block max-w-full truncate text-left font-mono text-code font-medium after:absolute after:inset-0 after:content-[''] focus-visible:outline-offset-[-2px] focus-visible:after:outline-2 focus-visible:after:-outline-offset-2 focus-visible:after:outline-iris focus-visible:outline-none"
        >
          {role.name}
        </button>
      </Cell>
      <Cell className="py-2">
        <span className="flex min-w-0 items-center gap-2.5">
          <StateGlyph name={view.glyph} />
          <span className="min-w-0">
            <span className="block truncate text-md leading-5" title={view.modelName}>
              {view.modelName}
            </span>
            <span className="block truncate text-xs leading-4 text-fg-3 group-aria-selected/row:text-fg-2" title={line}>
              {line}
            </span>
          </span>
        </span>
      </Cell>
      <Cell className="py-2">
        <span className="flex items-start gap-1.5 text-xs leading-[18px] text-fg-2" title={cost.hint ?? undefined}>
          <CostMark cost={view.cost} />
          <span className="min-w-0 [overflow-wrap:anywhere]">{cost.text}</span>
        </span>
      </Cell>
      <Cell numeric align="right" className={today === 0 || today === null ? 'text-fg-3 group-aria-selected/row:text-fg-2' : undefined}>
        {today === null ? (
          <>
            <span aria-hidden="true" title={t('roles.table.todayUnknown')}>
              {EN_DASH}
            </span>
            <span className="sr-only">{t('roles.table.todayUnknown')}</span>
          </>
        ) : (
          format.number(today)
        )}
      </Cell>
      <Cell align="right" className="py-2">
        <span className="relative z-1 flex items-center justify-end">
          <RowMenu name={role.name} disabled={disabled} onEdit={onEdit} onCopyName={onCopyName} onClear={onClear} />
        </span>
      </Cell>
    </Row>
  );
}
