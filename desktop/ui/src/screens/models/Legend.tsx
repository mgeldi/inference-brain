// What the colours of the bars mean, once under the list (DESIGN.md "Fit bar"): on the GPU, in
// system memory, does not fit, and the card's own limit, with the one scale every bar shares.
import { TableFooter } from '../../components/ui/Table';
import { useI18n } from '../../i18n/react';
import { cn } from '../../lib/cn';
import { SCALE } from './words';
import { gbText } from '../../lib/size';

interface LegendProps {
  /** The card's size in GB: where the tick sits. */
  readonly markGb: number;
  /** Inside the table's frame (the list) or alone under the cards. */
  readonly footer?: boolean;
  /** The note at the right when the bars do not stand for a model's own memory setting (the search). */
  readonly scale?: string;
  readonly className?: string;
}

function Swatch({ className }: { readonly className: string }) {
  return <i aria-hidden="true" className={cn('block h-1.5 w-3.5 rounded-[2px]', className)} />;
}

export function Legend({ markGb, footer = false, scale, className }: LegendProps) {
  const i18n = useI18n();
  const { t, format } = i18n;
  const entries = (
    <>
      <span className="inline-flex items-center gap-1.5 whitespace-nowrap">
        <Swatch className="bg-mem-weights" />
        {t('models.legend.gpu')}
      </span>
      <span className="inline-flex items-center gap-1.5 whitespace-nowrap">
        <Swatch className="bg-mem-offload" />
        {t('models.legend.system')}
      </span>
      <span className="inline-flex items-center gap-1.5 whitespace-nowrap">
        <Swatch className="bg-mem-over" />
        {t('models.legend.over')}
      </span>
      <span className="inline-flex items-center gap-1.5 whitespace-nowrap">
        <i aria-hidden="true" className="block h-3 w-px bg-mem-mark" />
        {t('models.legend.mark', { gpu: gbText(i18n, markGb) })}
      </span>
      <span className="ml-auto text-fg-3 max-[1099px]:ml-0">{scale ?? t('models.legend.scale', { max: format.number(SCALE.max) })}</span>
    </>
  );
  if (footer) return <TableFooter aria-label={t('models.legend.label')} className={className}>{entries}</TableFooter>;
  return (
    <div
      role="group"
      aria-label={t('models.legend.label')}
      className={cn('flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-fg-2', className)}
    >
      {entries}
    </div>
  );
}
