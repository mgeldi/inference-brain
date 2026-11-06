// The table of roles: a real table with a header row and a row per role. The columns are the role's
// name as apps send it, the model and mode it names, what a request to it costs and how many it got
// today.
import { Columns, HeadCell, Table, TableFrame } from '../../components/ui/Table';
import { useI18n } from '../../i18n/react';
import type { RoleView } from './model';
import { RoleRow } from './RoleRow';
import type { RowActions } from './RowMenu';

interface RoleTableProps extends RowActions {
  readonly views: readonly RoleView[];
  readonly selected: string | null;
  /** Requests today by role name; `null` when the daemon does not count them. */
  readonly today: Readonly<Record<string, number>> | null;
  readonly onSelect: (name: string) => void;
  readonly disabled: boolean;
}

export function RoleTable({ views, selected, today, onSelect, onEdit, onCopyName, onClear, disabled }: RoleTableProps) {
  const { t } = useI18n();
  return (
    <TableFrame className="min-w-0">
      <Table aria-label={t('roles.table.label')}>
        <Columns widths={['132px', undefined, '30%', '72px', '48px']} />
        <thead>
          <tr>
            <HeadCell>{t('roles.table.role')}</HeadCell>
            <HeadCell>{t('roles.table.model')}</HeadCell>
            <HeadCell>{t('roles.table.cost')}</HeadCell>
            <HeadCell align="right">{t('roles.table.today')}</HeadCell>
            <HeadCell>
              <span className="sr-only">{t('roles.table.actions')}</span>
            </HeadCell>
          </tr>
        </thead>
        <tbody>
          {views.map((view) => (
            <RoleRow
              key={view.role.name}
              view={view}
              selected={selected === view.role.name}
              today={today === null ? null : (today[view.role.name] ?? 0)}
              onSelect={onSelect}
              onEdit={onEdit}
              onCopyName={onCopyName}
              onClear={onClear}
              disabled={disabled}
            />
          ))}
        </tbody>
      </Table>
    </TableFrame>
  );
}
