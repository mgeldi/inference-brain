// The resource meter at the foot of the sidebar: the card and the machine, each in one bar of the
// model's part and the other programs' part, above the live-model card. While the card is lent (a
// GPU lease) its bar has a third part, the loan, in the colour the start page's memory card gives
// it; the legend names it in one word ("Lent") and the tooltip names the holder. It is a link to
// the memory card of the start page, which draws the same numbers with one more level of detail; the
// meter's own breakdown is in its tooltip, for a bar that is not explained asks a question every
// time. Tight (the mockup's 92 %) is a warn-coloured number and one line naming what is left: the
// bars themselves stay as they are, because colour is the third signal and the glyph and the word
// carry the message. Below 960 px the sidebar is a rail and the meter is two short bars with the
// numbers in the tooltip; in a window under 760 px high the legend and the hardware line go to the
// tooltip as well. Every figure is the daemon's, and a figure the daemon does not have is "–",
// never a zero and never a guess (`app/resources.ts`).
import { TriangleAlert } from 'lucide-react';
import type { ReactNode } from 'react';
import { Link } from 'react-router';

import { Icon } from '../components/ui/Icon';
import { Tooltip } from '../components/ui/Tooltip';
import { NBSP } from '../i18n';
import { useI18n } from '../i18n/react';
import { cn } from '../lib/cn';
import { pct } from '../lib/format';
import { useAppState, useDashboard } from './AppContext';
import { HOME } from './routes';
import { useRail } from './useRail';
import {
  cpuLabel,
  freeGb,
  isTight,
  resourcesOf,
  segmentPcts,
  type ResourcePool,
  type Resources,
} from './resources';

/** The meter's card: 6 px bars of radius 3, the measures of the fit bar, on a 10/12 padding. */
const BAR = 'flex h-1.5 gap-0.5 overflow-hidden rounded-[3px] bg-mem-free';

/** A bar's sentence for assistive technology: what is in use, the model's part and, on a lent card, the loan. */
function barSentence(pool: ResourcePool, label: string, unit: string, i18n: ReturnType<typeof useI18n>): string {
  const { t, format } = i18n;
  const number = (gb: number): string => format.number(gb, 1);
  const figures = { pool: label, used: number(pool.usedGb), total: number(pool.totalGb), model: number(pool.modelGb), unit };
  if (!pool.modelKnown) return t('home.memory.meterBarUnknown', figures);
  return pool.loanGb > 0
    ? t('home.memory.meterBarLoan', { ...figures, loan: number(pool.loanGb), holder: format.list(pool.loanHolders) })
    : t('home.memory.meterBar', figures);
}

interface PoolProps {
  readonly pool: ResourcePool | null;
  /** The pool's name in full, and its short one for the rail. */
  readonly label: string;
  readonly shortLabel: string;
  /** The rail: 28 px bars, the short name, no numbers. */
  readonly rail: boolean;
  /** The unit that follows every number. */
  readonly unit: string;
}

/** One pool: its name, its numbers, its bar, and the warn line when it is tight. */
function Pool({ pool, label, shortLabel, rail, unit }: PoolProps) {
  const i18n = useI18n();
  const { t, format } = i18n;
  const number = (gb: number): string => format.number(gb, 1);
  const tight = isTight(pool);
  const left = freeGb(pool);
  const widths = segmentPcts(pool);
  return (
    <div className="grid min-w-0 gap-1.5" data-meter-pool={shortLabel}>
      {/* Label and numbers side by side when the sidebar's font leaves the room — WebKitGTK's fonts
          are wider than the headless ones — and stacked (label line, numbers right-aligned below)
          when it does not. A number is never cut: the line wraps, and only the label gives way. */}
      <div className={cn('flex min-w-0 flex-wrap items-baseline gap-x-2 gap-y-0.5 text-xs leading-4 whitespace-nowrap', rail && 'justify-center')}>
        <span className={cn('min-w-0 shrink truncate text-fg-2', rail && 'sr-only text-fg-3')}>
          <span className={rail ? 'hidden' : undefined}>{label}</span>
          <span className={rail ? undefined : 'sr-only'}>{shortLabel}</span>
        </span>
        {pool === null ? (
          <span className={cn('ml-auto min-w-0 max-w-full text-right whitespace-normal text-fg-3', rail && 'hidden')} data-meter-value="none">
            {t('home.memory.meterNoData')}
          </span>
        ) : (
          // The figure keeps one line while it fits; a language longer than the card breaks it inside
          // the card (right-aligned under its label), never past the card's edge.
          <span
            className={cn('ml-auto min-w-0 max-w-full text-right whitespace-normal text-fg-3 [overflow-wrap:anywhere]', rail && 'hidden')}
            data-meter-value="used"
          >
            <b className={cn('font-medium tabular-nums text-fg', tight && 'text-warn-fg')}>{number(pool.usedGb)}</b>
            <span className="tabular-nums">{t('home.memory.meterRest', { total: number(pool.totalGb), unit })}</span>
          </span>
        )}
      </div>
      <div
        className={cn(BAR, rail && 'w-7')}
        role="img"
        aria-label={pool === null ? t('home.memory.meterBarNoData', { pool: label }) : barSentence(pool, label, unit, i18n)}
      >
        {pool === null ? null : (
          // An unreadable pool is an empty track: nothing is drawn and nothing is guessed.
          <>
            <i className="block h-full flex-none bg-mem-weights" style={{ width: pct(widths.modelPct) }} />
            {/* The parts of a bar stand beside each other with a gap of 2 px between them: the gap
                is taken from the parts after the model (they may shrink, never grow), so the bar
                shows exactly the share it is given and never runs past the track that holds it. The
                loan is drawn only while a lease holds some of the card, in the colour of the start
                page's memory card. */}
            {pool.loanGb > 0 ? (
              <i className="block h-full min-w-0 shrink grow-0 bg-mem-engine" style={{ flexBasis: pct(widths.loanPct) }} data-meter-loan />
            ) : null}
            <i className="block h-full min-w-0 shrink grow-0 bg-mem-other" style={{ flexBasis: pct(widths.otherPct) }} />
          </>
        )}
      </div>
      {tight && left !== null ? (
        <p className="m-0 flex min-w-0 items-center gap-1.5 text-xs leading-4 text-warn-fg">
          <Icon icon={TriangleAlert} size={12} aria-hidden="true" className="flex-none text-warn" />
          <span className={rail ? 'sr-only' : undefined}>
            {t('home.memory.meterTight', { size: `${format.number(left, 1)}${NBSP}${unit}` })}
          </span>
        </p>
      ) : null}
    </div>
  );
}

interface BreakdownProps {
  readonly pool: ResourcePool | null;
  readonly label: string;
  readonly unit: string;
}

interface BreakdownRow {
  readonly label: string;
  readonly value: string;
  /** A figure that is not a part of the use but a size beside it (free, installed): muted. */
  readonly bare?: boolean;
  /** A label that may be long and is shown whole, over as many lines as it takes. */
  readonly wrap?: boolean;
}

/** One pool of the breakdown: the same numbers as the bar, the free space named with them. */
function Breakdown({ pool, label, unit }: BreakdownProps) {
  const { t, format } = useI18n();
  const rows: readonly BreakdownRow[] =
    pool === null
      ? []
      : [
          ...(pool.wholeUse
            ? [
                { label: t('home.memory.legendModel'), value: pool.modelKnown ? format.number(pool.modelGb, 1) : t('home.memory.meterNoData') },
                // The holder is named here, in the start page's words ("voice-agent (loan)"); a name
                // may be long, so this row wraps where the others cut.
                ...(pool.loanGb > 0
                  ? [{ label: t('home.memory.legendLoan', { holder: format.list(pool.loanHolders) }), value: format.number(pool.loanGb, 1), wrap: true }]
                  : []),
                { label: t(pool.modelKnown ? 'home.memory.legendOthers' : 'home.memory.unattributed'), value: format.number(pool.otherGb, 1) },
                { label: t('home.memory.meterFree'), value: format.number(Math.max(0, pool.totalGb - pool.usedGb), 1), bare: true },
              ]
            : [
                { label: t('home.memory.legendModel'), value: format.number(pool.modelGb, 1) },
                { label: t('home.memory.meterOfInstalled'), value: format.number(pool.totalGb, 1), bare: true },
              ]),
        ];
  return (
    <div>
      <div className="flex items-baseline justify-between gap-3 text-xs leading-4 text-fg-2">
        <span>{label}</span>
        <span className="tabular-nums text-fg-3">
          {pool === null ? t('home.memory.meterNoData') : t('home.memory.meterCapacityOf', { total: format.number(pool.totalGb, 1), unit })}
        </span>
      </div>
      {pool === null ? (
        <p className="m-0 mt-1 max-w-[36ch] text-xs leading-[18px] text-fg-3">{t('home.memory.gpuUnreadable')}</p>
      ) : (
        <ul className="m-0 mt-1 grid list-none gap-0.5 p-0 text-xs leading-4 text-fg-2">
          {rows.map((row) => (
            <li key={row.label} className={cn('flex min-w-0 gap-2', row.wrap === true ? 'items-baseline' : 'items-center', row.bare === true && 'text-fg-3')}>
              <span className={row.wrap === true ? 'min-w-0 [overflow-wrap:anywhere]' : 'min-w-0 truncate'}>{row.label}</span>
              <span className="ml-auto flex-none whitespace-nowrap tabular-nums">{row.value}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/**
 * What the bar of each pool is: the model in one colour, the other programs in the next, and while
 * the card is lent the loan between them, in one word (the tooltip names who holds it). Where the host
 * cannot say what the model holds (Windows: `nvidia-smi` under WDDM names no memory of the process),
 * the bars have no model part, and the legend names only what they show.
 */
function Legend({ lent, attributed }: { readonly lent: boolean; readonly attributed: boolean }) {
  const { t } = useI18n();
  if (!attributed) {
    return (
      <div className="flex flex-wrap gap-x-3 gap-y-0.5 text-xs leading-4 text-fg-3" data-meter-legend-unattributed>
        <span className="inline-flex items-center gap-1.5 whitespace-nowrap">
          <i aria-hidden="true" className="block size-2 flex-none rounded-[2px] bg-mem-other" />
          {t('home.memory.legendInUse')}
        </span>
      </div>
    );
  }
  return (
    <div className="flex flex-wrap gap-x-3 gap-y-0.5 text-xs leading-4 text-fg-3">
      <span className="inline-flex items-center gap-1.5 whitespace-nowrap">
        <i aria-hidden="true" className="block size-2 flex-none rounded-[2px] bg-mem-weights" />
        {t('home.memory.legendModel')}
      </span>
      {lent ? (
        <span className="inline-flex items-center gap-1.5 whitespace-nowrap" data-meter-legend-loan>
          <i aria-hidden="true" className="block size-2 flex-none rounded-[2px] bg-mem-engine" />
          {t('home.memory.meterLegendLoan')}
        </span>
      ) : null}
      <span className="inline-flex items-center gap-1.5 whitespace-nowrap">
        <i aria-hidden="true" className="block size-2 flex-none rounded-[2px] bg-mem-other" />
        {t('home.memory.legendOthers')}
      </span>
    </div>
  );
}

/**
 * The machine the meter measures: the card on one line, the processor and its threads on the next
 * (owner, rc15: "16 threads" under the card's name named no processor). Both wrap rather than cut
 * (rc13): a name takes up to two lines and only a longer one ends in an ellipsis; the thread count
 * is one piece that moves to the next line as a whole. The processor is named the way a person reads
 * it (`cpuLabel`); the tooltip carries the system's whole names.
 */
function HardwareLine({ resources }: { readonly resources: Resources }): ReactNode {
  const { t, format } = useI18n();
  const name = resources.gpuName ?? t('home.memory.meterGpuNoName');
  const threads = resources.threads === null ? null : t('home.memory.meterThreads', { count: format.number(resources.threads) });
  const cpu = resources.cpuName === null ? null : cpuLabel(resources.cpuName);
  const machine = [resources.cpuName, threads].filter((part): part is string => part !== null).join(t('home.memory.meterDot'));
  const title = machine === '' ? name : `${name}\n${machine}`;
  return (
    <div className="grid min-w-0 gap-0.5 border-t border-line pt-2 text-xs leading-4 text-fg-3" title={title} data-hardware-line>
      <span className="line-clamp-2 min-w-0 [overflow-wrap:anywhere]" data-hardware-gpu>
        {name}
      </span>
      {cpu === null && threads === null ? null : (
        // The dot between processor and threads sits in the gap, left of the count: on one line it
        // separates them, and when the count moves to a line of its own the dot is clipped.
        <div className="flex min-w-0 flex-wrap items-baseline gap-x-3 overflow-hidden" data-hardware-cpu>
          {cpu === null ? null : <span className="line-clamp-2 min-w-0 [overflow-wrap:anywhere]">{cpu}</span>}
          {threads === null ? null : (
            <span className={cn('relative whitespace-nowrap', cpu !== null && "before:absolute before:right-full before:w-3 before:text-center before:content-['·']")}>
              {threads}
            </span>
          )}
        </div>
      )}
    </div>
  );
}

/** The meter's accessible sentence: every pool in words, with the tight one named as one and the loan of a lent card named with its holder. */
function ariaOf(resources: Resources, i18n: ReturnType<typeof useI18n>): string {
  const { t, format } = i18n;
  const number = (gb: number): string => format.number(gb, 1);
  const unit = t('unit.gigabyte');
  const parts: string[] = [];
  if (resources.gpu === null) parts.push(t('home.memory.meterAriaNoGpu'));
  else {
    const gpu = t('home.memory.meterAriaGpu', { used: number(resources.gpu.usedGb), total: number(resources.gpu.totalGb), unit });
    const lent =
      resources.gpu.loanGb > 0
        ? t('home.memory.meterAriaLoan', { loan: number(resources.gpu.loanGb), unit, holder: format.list(resources.gpu.loanHolders) })
        : '';
    parts.push(`${gpu}${isTight(resources.gpu) ? t('home.memory.meterAriaTight') : ''}${lent}`);
  }
  if (resources.ram !== null) {
    parts.push(
      t('home.memory.meterAriaRam', {
        used: number(resources.ram.usedGb),
        total: number(resources.ram.totalGb),
        unit,
      }),
    );
  }
  return t('home.memory.meterAria', { parts: parts.join(t('home.memory.meterAriaJoin')) });
}

/**
 * The card above the live-model card. Nothing here is measured by the page: every figure is the
 * daemon's, and the meter shows nothing where the daemon says nothing.
 */
export function ResourceMeter() {
  const i18n = useI18n();
  const { t } = i18n;
  const dashboard = useDashboard('gpu', 'host', 'status');
  const product = useAppState((state) => state.product);
  const rail = useRail();
  if (dashboard === null) return null;
  const resources = resourcesOf(dashboard, product);
  const unit = t('unit.gigabyte');
  const lent = (resources.gpu?.loanGb ?? 0) > 0;
  const attributed = resources.gpu?.modelKnown !== false && resources.ram?.modelKnown !== false;
  const breakdown = (
    <div className="grid gap-2">
      <Breakdown pool={resources.gpu} label={t('home.memory.gpu')} unit={unit} />
      <Breakdown pool={resources.ram} label={t('home.memory.ram')} unit={unit} />
      {rail ? <Legend lent={lent} attributed={attributed} /> : null}
    </div>
  );
  const meter = (
    <Link
      to={HOME.path}
      className={cn(
        'mt-auto block min-w-0 rounded-lg border border-line bg-surface px-3 py-2.5 text-left shadow-hi transition-colors duration-(--ib-duration-fast) hover:border-line-strong focus-visible:border-line-strong',
        // The rail's card is 40 px with 28 px bars: 6 px of padding each side, no more.
        rail ? 'mx-auto w-10 px-1.5' : 'grid grid-cols-[minmax(0,1fr)] gap-2.5',
      )}
      data-meter="resources"
    >
      {/* The whole block is a link, so its sentence is its content: the summary of both pools in
          words a reader can take in one breath, then the bars and their numbers as they stand. */}
      <span className="sr-only">{ariaOf(resources, i18n)}</span>
      <Pool pool={resources.gpu} label={t('home.memory.gpu')} shortLabel={t('home.memory.meterGpuShort')} rail={rail} unit={unit} />
      <Pool pool={resources.ram} label={t('home.memory.ram')} shortLabel={t('home.memory.meterRamShort')} rail={rail} unit={unit} />
      {rail ? null : (
        // The legend and the hardware line are for a window that has the room: a short window keeps
        // its bars, its numbers and its verdict, and the tooltip names the bars there too.
        <div className="grid gap-2.5 [@media(max-height:760px)]:hidden">
          <Legend lent={lent} attributed={attributed} />
          <HardwareLine resources={resources} />
        </div>
      )}
    </Link>
  );
  return (
    <Tooltip content={breakdown} side="right">
      {meter}
    </Tooltip>
  );
}
