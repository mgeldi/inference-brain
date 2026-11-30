// The table of engines: families as groups, the builds of each beneath. A real table: a header row,
// a group row per family (`th scope="rowgroup"`) and a row per build.
import { ArrowRight } from 'lucide-react';
import { Link } from 'react-router';
import { engineModelsPath } from '../../app/routes';
import { Icon } from '../../components/ui/Icon';
import { Fragment } from 'react';

import type { JobSnapshot } from '../../api';
import { HeadCell, Table, TableFrame } from '../../components/ui/Table';
import { useI18n } from '../../i18n/react';
import { cn } from '../../lib/cn';
import { engineTier } from '../../lib/engineTier';
import { EngineRow, type RowHandlers } from './EngineRow';
import { RUNS_ON_HIDING } from './layout';
import type { Overview } from './model';
import { familyDesc, familyName } from './words';

interface BuildTableProps extends RowHandlers {
  readonly overview: Overview;
  readonly selected: string | null;
  readonly jobOf: (key: string) => JobSnapshot | null;
}

/** The cells of a group row: the same band across the table, whatever columns the window has kept. */
const GROUP_CELL =
  'h-(--ib-row-head) border-b border-line bg-[color-mix(in_srgb,var(--ib-panel)_50%,var(--ib-surface))] px-4 text-left text-xs font-normal text-fg-3';

export function BuildTable({ overview, selected, jobOf, ...handlers }: BuildTableProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const showRunsOn = overview.families.some((family) => family.rows.some((row) => row.runsOn.length > 0));
  return (
    <TableFrame className="min-w-0">
      <Table aria-label={t('engines.table.label')}>
        <colgroup>
          <col style={{ width: '28%' }} />
          <col />
          <col className={cn(!showRunsOn && 'hidden', RUNS_ON_HIDING)} style={{ width: '84px' }} />
          <col style={{ width: '68px' }} />
          <col style={{ width: '160px' }} />
        </colgroup>
        <thead>
          <tr>
            <HeadCell>{t('engines.table.build')}</HeadCell>
            <HeadCell>{t('engines.table.status')}</HeadCell>
            <HeadCell className={cn(!showRunsOn && 'hidden', RUNS_ON_HIDING)}>{t('engines.table.runsOn')}</HeadCell>
            <HeadCell align="right">{t('engines.table.models')}</HeadCell>
            <HeadCell>
              <span className="sr-only">{t('engines.table.actions')}</span>
            </HeadCell>
          </tr>
        </thead>
        <tbody>
          {overview.families.map((family) => {
            const name = familyName(i18n, family.def.id);
            return (
              <Fragment key={family.def.id}>
                <tr>
                  <th scope="rowgroup" colSpan={2} className={GROUP_CELL}>
                    <span className="flex items-baseline gap-2 whitespace-nowrap">
                      <b className="text-sm font-semibold text-fg">{name}</b>
                      {engineTier(family.def.id) === 'preview' ? (
                        <span data-tier="preview" title={t('engines.tier.previewHint')} className="flex-none rounded-full border border-line px-1.5 text-xs leading-4 text-fg-2">
                          {t('engines.tier.preview')}
                        </span>
                      ) : null}
                      {/* A plain link: the window's navigation guard opens an address outside the app in the system browser. */}
                      {family.projectUrl === null ? null : (
                        <a href={family.projectUrl} rel="noopener noreferrer" aria-label={t('engines.projectPage.label', { engine: name })} className="shrink-0 underline">
                          {t('engines.projectPage.link')}
                        </a>
                      )}
                      <span className="min-w-0 truncate">{familyDesc(i18n, family.def.id)}</span>
                    </span>
                  </th>
                  {/* One cell per column that can go: a cell that spans a column that is not there makes the table a column wider. */}
                  <th aria-hidden="true" className={cn(GROUP_CELL, !showRunsOn && 'hidden', RUNS_ON_HIDING)} />
                  <td colSpan={2} className={cn(GROUP_CELL, 'text-right')}>
                    <Link to={engineModelsPath(family.def.backends[0] ?? family.def.id)}
                      aria-label={t('engines.catalog.title', { engine: name })}
                      className="inline-flex min-h-6 items-center gap-1 rounded-sm font-medium text-fg-2 hover:text-fg hover:underline">
                      {t('nav.models')} <Icon icon={ArrowRight} size={14} />
                    </Link>
                  </td>
                </tr>
                {family.rows.map((row) => (
                  <EngineRow
                    key={row.key}
                    row={row}
                    family={name}
                    system={overview.system}
                    selected={selected === row.key}
                    job={jobOf(row.key)}
                    showRunsOn={showRunsOn}
                    {...handlers}
                  />
                ))}
              </Fragment>
            );
          })}
        </tbody>
      </Table>
    </TableFrame>
  );
}
