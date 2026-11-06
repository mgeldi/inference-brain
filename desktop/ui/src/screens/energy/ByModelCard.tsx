// Who had the machine over the period: each model, no model, and the GPU lent to other apps, with
// what that cost (or the energy it used, without a price), its share and, for a model, the time it
// was loaded. It is attribution by who was loaded, idle time included, not by process: the card is
// labelled an estimate and says so. The daemon sorts the owners; the card picks fields.
import type { EnergyHistory, EnergyOwner } from '../../api/energy';
import { Card, CardBody, CardHeader } from '../../components/ui/Card';
import { PlainPill } from '../../components/ui/Tag';
import type { I18n } from '../../i18n';
import { useI18n } from '../../i18n/react';
import { energyText, money } from './format';

interface ByModelCardProps {
  readonly history: EnergyHistory | null;
}

function nameOf(owner: EnergyOwner, i18n: I18n): string {
  if (owner.kind === 'none') return i18n.t('energy.byModel.none');
  if (owner.kind === 'lent') return i18n.t('energy.byModel.lent');
  return owner.name ?? owner.model ?? '';
}

/** The card. */
export function ByModelCard({ history }: ByModelCardProps) {
  const i18n = useI18n();
  const { t, format } = i18n;
  const currency = history?.currency ?? null;
  const priced = currency !== null;
  const owners = history?.owners ?? [];
  const whole = history === null ? null : priced ? history.totals.total_cost : history.totals.total_wh;
  return (
    <Card aria-labelledby="energy-by-model">
      <CardHeader
        level={2}
        title={<span id="energy-by-model">{t('energy.byModel.title')}</span>}
        meta={<PlainPill className="h-5">{t('activity.energy.estimate')}</PlainPill>}
      />
      <CardBody>
        {history !== null && owners.length === 0 ? (
          <p className="m-0 text-fg-3">{t('energy.byModel.empty')}</p>
        ) : (
          <ul className="m-0 grid list-none gap-2.5 p-0" data-owners>
            {owners.map((owner) => {
              const value = priced ? owner.total_cost : owner.total_wh;
              return (
                <li key={`${owner.kind}-${owner.model ?? ''}`} className="grid grid-cols-[minmax(0,1fr)_auto_auto] items-baseline gap-x-3" data-owner={owner.kind}>
                  <span className="min-w-0 [overflow-wrap:anywhere]">
                    <span className="font-medium">{nameOf(owner, i18n)}</span>
                    {owner.kind === 'model' ? (
                      <span className="block text-xs text-fg-3">{t('energy.byModel.loaded', { time: format.duration(owner.recorded_s * 1000) })}</span>
                    ) : null}
                  </span>
                  <span className="tabular-nums" data-value>
                    {value === null ? '' : currency === null ? energyText(value, i18n) : money(value, currency, i18n)}
                  </span>
                  <span className="w-12 text-right text-fg-3 tabular-nums">
                    {value === null || whole === null || whole <= 0 ? '' : format.percent(value / whole)}
                  </span>
                </li>
              );
            })}
          </ul>
        )}
        <p className="m-0 mt-3 text-xs text-fg-3">{t('energy.byModel.note')}</p>
      </CardBody>
    </Card>
  );
}
