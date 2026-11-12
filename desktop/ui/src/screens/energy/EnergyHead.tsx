// The head of the Energy page: the title, the line under it, and where the period is chosen: Day,
// Week, Month, Year or two dates; ‹ and › to the period before and after, and a button back to the
// one that holds now. The two dates are native date fields, so the locale writes them; an order the
// data cannot have (the start after the end) is said under the fields and the old data stays.
import { ChevronLeft, ChevronRight } from 'lucide-react';
import type { ReactNode } from 'react';

import { useAppState } from '../../app/AppContext';
import { Button, IconButton } from '../../components/ui/Button';
import { Field, Input } from '../../components/ui/Field';
import { SegmentedControl } from '../../components/ui/SegmentedControl';
import type { MessageKey } from '../../i18n';
import { useI18n } from '../../i18n/react';
import { CUSTOM_MIN_DATE, dateValue, hasNext, holds, PERIOD_KINDS, periodLabel, type CustomError, type Period, type PeriodKind } from './period';

const KIND_WORD: Readonly<Record<PeriodKind, MessageKey>> = {
  day: 'energy.period.day',
  week: 'energy.period.week',
  month: 'energy.period.month',
  year: 'energy.period.year',
  custom: 'energy.period.custom',
};

const ERROR_WORD: Readonly<Record<CustomError, MessageKey>> = {
  notADate: 'energy.range.notADate',
  tooEarly: 'energy.range.tooEarly',
  order: 'energy.range.invalid',
  tooLong: 'energy.range.tooLong',
};

const THIS_WORD: Readonly<Record<Exclude<PeriodKind, 'custom'>, MessageKey>> = {
  day: 'energy.period.thisDay',
  week: 'energy.period.thisWeek',
  month: 'energy.period.thisMonth',
  year: 'energy.period.thisYear',
};

interface EnergyHeadProps {
  /** The daemon keeps a ledger: the period can be picked. A daemon that does not has only the title. */
  readonly picking: boolean;
  readonly period: Period;
  readonly nowMs: number;
  readonly kind: PeriodKind;
  readonly onKind: (kind: PeriodKind) => void;
  readonly onStep: (direction: -1 | 1) => void;
  readonly onToday: () => void;
  /** The two dates as typed, and why they are not a period, when they are not. */
  readonly from: string;
  readonly to: string;
  readonly error: CustomError | null;
  readonly onFrom: (value: string) => void;
  readonly onTo: (value: string) => void;
  /** Under the line: the words of something that is wrong with the ledger. */
  readonly children?: ReactNode;
}

/** The head. */
export function EnergyHead({ picking, period, nowMs, kind, onKind, onStep, onToday, from, to, error, onFrom, onTo, children }: EnergyHeadProps) {
  const i18n = useI18n();
  const { t, dynamic } = i18n;
  // A PC whose CPU reports no power (any Windows PC: the meter reads sysfs) records the GPU alone.
  const gpuOnly = useAppState((state) => {
    const sources = state.dashboard?.energy?.sources ?? null;
    return sources !== null && sources.cpu === null && sources.gpu !== null;
  });
  return (
    <div className="mb-6">
      <div className="flex items-start gap-x-4 gap-y-3 max-[899px]:flex-wrap">
        <div className="min-w-0">
          <h1 className="m-0 text-xl font-semibold">{t('energy.title')}</h1>
          <p className="m-0 mt-1 text-fg-2">{t(gpuOnly ? 'energy.subGpu' : 'energy.sub')}</p>
        </div>
        {picking ? (
        <div className="ml-auto grid min-w-0 justify-items-end gap-2 max-[899px]:ml-0 max-[899px]:justify-items-start">
          <SegmentedControl
            label={t('energy.period.label')}
            value={kind}
            onValueChange={onKind}
            options={PERIOD_KINDS.map((id) => ({ value: id, label: dynamic(KIND_WORD[id]) }))}
          />
          {kind === 'custom' ? (
            <div className="flex flex-wrap items-start justify-end gap-3" role="group" aria-label={t('energy.range.label')}>
              <Field label={t('energy.range.from')}>
                {(control) => (
                  <Input
                    {...control}
                    type="date"
                    numeric
                    value={from}
                    aria-invalid={error === null ? undefined : true}
                    min={CUSTOM_MIN_DATE}
                    max={dateValue(nowMs)}
                    onChange={(event) => {
                      onFrom(event.target.value);
                    }}
                  />
                )}
              </Field>
              <Field label={t('energy.range.to')}>
                {(control) => (
                  <Input
                    {...control}
                    type="date"
                    numeric
                    value={to}
                    aria-invalid={error === null ? undefined : true}
                    min={CUSTOM_MIN_DATE}
                    max={dateValue(nowMs)}
                    onChange={(event) => {
                      onTo(event.target.value);
                    }}
                  />
                )}
              </Field>
            </div>
          ) : (
            <div className="flex flex-wrap items-center justify-end gap-1.5">
              <IconButton
                icon={ChevronLeft}
                label={t('energy.period.previous')}
                data-step="previous"
                onClick={() => {
                  onStep(-1);
                }}
              />
              <span className="min-w-[8ch] px-1 text-center font-medium tabular-nums" data-period aria-live="polite">
                {periodLabel(period, i18n)}
              </span>
              <IconButton
                icon={ChevronRight}
                label={t('energy.period.next')}
                data-step="next"
                disabled={!hasNext(period, nowMs)}
                onClick={() => {
                  onStep(1);
                }}
              />
              <Button variant="ghost" size="sm" disabled={holds(period, nowMs)} onClick={onToday}>
                {dynamic(THIS_WORD[kind])}
              </Button>
            </div>
          )}
        </div>
        ) : null}
      </div>
      {picking && kind === 'custom' && error !== null ? (
        <p role="alert" className="m-0 mt-2 text-right text-xs text-bad-fg max-[899px]:text-left">
          {dynamic(ERROR_WORD[error])}
        </p>
      ) : null}
      {children}
    </div>
  );
}
