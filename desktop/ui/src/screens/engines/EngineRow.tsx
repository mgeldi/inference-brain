// One row of the table: the build (state glyph, name, version and where it came from), how far it is
// known, what it runs on, how many models use it, and its one button. The name is the one focusable
// element that stretches over the row, so the whole row selects; the buttons sit above it.
import { Wrench } from 'lucide-react';

import type { JobSnapshot } from '../../api';
import { Button } from '../../components/ui/Button';
import { Cell, Row as TableRow } from '../../components/ui/Table';
import { StateGlyph } from '../../components/state/StateGlyph';
import type { GlyphName } from '../../components/state/glyphs';
import { useI18n } from '../../i18n/react';
import type { I18n } from '../../i18n';
import { MIDDLE_DOT } from '../../lib/symbols';
import { cn } from '../../lib/cn';
import type { Build, Row, System } from './model';
import { downloadPercent, installStage } from './installStage';
import { RUNS_ON_HIDING } from './layout';
import { primaryOf, type PrimaryKind } from './rowActions';
import { ReasonButton } from './ReasonButton';
import { RowMenu } from './RowMenu';
import { StatusCell } from './StatusCell';
import { COMMA, buildName, causeWords, dayText, switchLabel } from './words';

export interface RowHandlers {
  readonly onSelect: (key: string) => void;
  readonly onPrimary: (kind: PrimaryKind, row: Row) => void;
  readonly onRollback: (build: Build) => void;
  readonly onReinstall: (build: Build) => void;
  readonly onCopyPath: (build: Build) => void;
  readonly onRemove: (build: Build) => void;
}

interface EngineRowProps extends RowHandlers {
  readonly row: Row;
  /** The shown name of the group the row is in. */
  readonly family: string;
  readonly system: System;
  readonly selected: boolean;
  readonly job: JobSnapshot | null;
  /** Show the "runs on" column: some row of the table has something to say in it. */
  readonly showRunsOn: boolean;
}

/**
 * The glyph is the build's HEALTH, the same word the head of the page counts: a check for a build that works
 * (in use or not), a cross for one that does not, a ring where nobody could say. Whether a model runs on it
 * is the "In use" tag beside the name.
 */
export function glyphOf(row: Row, job: JobSnapshot | null): GlyphName {
  if (job !== null) return downloadPercent(job) === null ? 'loading' : 'dl';
  if (row.incompatibleGpu) return 'stopped';
  if (row.kind === 'missing') return 'none';
  if (row.status === 'broken') return 'failed';
  return row.healthKnown ? 'ready' : 'stopped';
}

function stateWord(row: Row, job: JobSnapshot | null, i18n: I18n): string {
  const { t } = i18n;
  if (job !== null) return installStage(job, i18n);
  if (row.incompatibleGpu) return t('engines.status.incompatible');
  if (row.kind === 'missing') return t('engines.build.stateMissing');
  return row.status === 'running' ? t('engines.build.stateRunning') : row.status === 'broken' ? t('engines.build.stateBroken') : t('engines.build.stateIdle');
}

function Version({ children }: { readonly children: string }) {
  return <span className="font-mono text-code tabular-nums">{children}</span>;
}

/** What the line under the name says, in parts: the version (set in mono) and the rest, and all of it as plain text. */
function secondaryOf(row: Row, i18n: I18n): { readonly version: string | null; readonly rest: string | null; readonly cause: string | null; readonly plain: string } {
  const { t, tn, locale } = i18n;
  if (row.kind === 'missing') {
    const waiting = row.waiting > 0 ? tn('engines.build.waiting', row.waiting) : null;
    return { version: null, rest: waiting, cause: null, plain: waiting ?? '' };
  }
  if (row.health.state === 'broken') {
    const cause = causeWords(row.health, i18n);
    return { version: null, rest: null, cause, plain: cause };
  }
  // The status column says where a build of the configuration comes from; the narrow line under the name keeps to the version.
  const origin = row.runtime.ownership === 'adopted' ? t('engines.build.adopted') : null;
  const note = row.variant ?? (row.installedMs === null ? origin : t('engines.build.since', { date: dayText(row.installedMs, locale) }));
  const rest = note === null ? null : ` ${MIDDLE_DOT} ${note}`;
  // A version nobody could read is a sentence, not a number: it is not set in the mono face.
  if (row.runtime.version === '') {
    const words = `${t('engines.build.versionUnknown')}${rest ?? ''}`;
    return { version: null, rest: words, cause: null, plain: words };
  }
  return { version: row.runtime.version, rest, cause: null, plain: `${row.runtime.version}${rest ?? ''}` };
}

/** The line under the name: the version and where it came from, the cause of a failure, or who waits. */
function Secondary({ line }: { readonly line: ReturnType<typeof secondaryOf> }) {
  if (line.cause !== null) {
    // fg-3 and bad-fg lose their 4.5:1 on the selected row's tint, so the text moves a step toward fg there.
    return <span className="text-bad-fg group-aria-selected/row:text-[color-mix(in_srgb,var(--ib-bad-fg)_65%,var(--ib-fg))]">{line.cause}</span>;
  }
  return (
    <>
      {line.version === null ? null : <Version>{line.version}</Version>}
      {line.rest}
    </>
  );
}

function PrimaryButton({ kind, reason, row, onPrimary, i18n }: { readonly kind: PrimaryKind; readonly reason: string | null; readonly row: Row; readonly onPrimary: RowHandlers['onPrimary']; readonly i18n: I18n }) {
  const { t } = i18n;
  const label = (kind === 'switch' && row.kind === 'build' ? switchLabel(i18n, row.compute) : null) ?? t(`engines.action.${kind === 'switch' ? 'update' : kind === 'setUp' ? 'setUp' : kind}`);
  if (reason !== null) return <ReasonButton label={label} reason={reason} />;
  const emphasis = kind === 'update' ? 'ghost' : kind === 'cancel' ? 'ghost' : 'secondary';
  return (
    <Button
      size="sm"
      variant={emphasis}
      icon={kind === 'repair' ? Wrench : undefined}
      onClick={() => {
        onPrimary(kind, row);
      }}
    >
      {label}
    </Button>
  );
}

export function EngineRow({ row, family, system, selected, job, showRunsOn, onSelect, onPrimary, onRollback, onReinstall, onCopyPath, onRemove }: EngineRowProps) {
  const i18n = useI18n();
  const { t } = i18n;
  // The name of an engine that is not installed is the state; the name of the offer beside an engine of
  // the owner's own says what it is, short enough for the column (the version stands in the state line,
  // the panel's title names both).
  const name =
    row.kind === 'missing'
      ? row.beside && row.pinned !== null
        ? t('engines.beside.rowName')
        : t('engines.build.notInstalled')
      : buildName(row.runtime, family, i18n);
  const line = secondaryOf(row, i18n);
  const primary = primaryOf(row, system, job !== null);
  const percent = job === null ? undefined : (downloadPercent(job) ?? undefined);
  const runsOn = row.runsOn.join(COMMA);
  const models = row.kind === 'missing' ? row.waiting : row.models;
  const spoken = row.kind === 'missing' && job === null ? null : `, ${stateWord(row, job, i18n)}`;
  return (
    <TableRow selected={selected} data-row={row.key}>
      <Cell className="py-2">
        <span className="flex min-w-0 items-center gap-2.5">
          <StateGlyph name={glyphOf(row, job)} progress={percent} />
          <span className="min-w-0">
            <span className="flex min-w-0 items-center gap-1.5">
              <button
                type="button"
                aria-current={selected ? 'true' : undefined}
                onClick={() => {
                  onSelect(row.key);
                }}
                className="block min-w-0 truncate text-left text-md leading-5 font-medium after:absolute after:inset-0 after:content-[''] focus-visible:outline-offset-[-2px] focus-visible:after:outline-2 focus-visible:after:-outline-offset-2 focus-visible:after:outline-iris focus-visible:outline-none"
                title={name}
              >
                {name}
                {spoken === null ? null : <span className="sr-only">{spoken}</span>}
              </button>
              {row.kind === 'build' && row.status === 'running' && job === null ? (
                <span data-in-use="true" aria-hidden="true" className="flex-none rounded-full border border-line px-1.5 text-xs leading-4 text-fg-2">
                  {t('engines.build.inUseTag')}
                </span>
              ) : null}
            </span>
            <span
              title={line.plain === '' ? undefined : line.plain}
              className={cn(
                'text-xs leading-4 text-fg-3 group-aria-selected/row:text-fg-2',
                line.cause === null ? 'block truncate' : 'line-clamp-2 [overflow-wrap:anywhere]',
              )}
            >
              <Secondary line={line} />
            </span>
          </span>
        </span>
      </Cell>
      <Cell className="py-2">
        <StatusCell row={row} system={system} job={job} />
      </Cell>
      <Cell muted className={cn('py-2', !showRunsOn && 'hidden', RUNS_ON_HIDING)}>
        {runsOn === '' ? null : <span className="block truncate text-xs/[18px]" title={runsOn}>{runsOn}</span>}
      </Cell>
      <Cell numeric align="right" className={cn('py-2', models === 0 && 'text-fg-3 group-aria-selected/row:text-fg-2')}>
        {models}
      </Cell>
      <Cell align="right" className="py-2">
        <span className="relative z-1 flex items-center justify-end gap-1">
          {primary === null ? null : (
            <PrimaryButton kind={primary.kind} reason={primary.reason === null ? null : t(primary.reason)} row={row} onPrimary={onPrimary} i18n={i18n} />
          )}
          {row.kind === 'build' ? (
            <RowMenu
              build={row}
              name={name}
              onRollback={onRollback}
              onReinstall={onReinstall}
              onCopyPath={onCopyPath}
              onRemove={onRemove}
            />
          ) : null}
        </span>
      </Cell>
    </TableRow>
  );
}
