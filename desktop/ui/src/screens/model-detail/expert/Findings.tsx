// The findings of the rules that read the model file (R-02, R-10, ...), as the preview reports them:
// the rule's number, a plain title where the page knows the rule, and the library's own words for what
// the launch states and why the rule holds. A finding changes nothing about the start; it is a fact
// worth knowing before the settings are applied.
import { TriangleAlert } from 'lucide-react';
import { memo } from 'react';

import type { PlanWarning } from '../../../api/preview';
import { Card } from '../../../components/ui/Card';
import { Icon } from '../../../components/ui/Icon';
import { Tag } from '../../../components/ui/Tag';
import type { I18n } from '../../../i18n';
import { useI18n } from '../../../i18n/react';

/** The title of a rule the page knows by its number; any other rule says only to check the setting. */
export function ruleTitle(i18n: I18n, rule: string): string {
  if (rule === 'R-02') return i18n.t('modelExpert.warnings.titles.r02');
  if (rule === 'R-10') return i18n.t('modelExpert.warnings.titles.r10');
  return i18n.t('modelExpert.warnings.titles.other');
}

export const Findings = memo(function Findings({ warnings }: { readonly warnings: readonly PlanWarning[] }) {
  const i18n = useI18n();
  const { t } = i18n;
  if (warnings.length === 0) return null;
  return (
    <Card id="md-findings" aria-label={t('modelExpert.warnings.label')}>
      <p className="m-0 px-4 pt-3 text-xs text-fg-3">{t('modelExpert.warnings.lead')}</p>
      <ul className="m-0 grid list-none divide-y divide-line p-0">
        {warnings.map((warning) => (
          <li key={`${warning.rule}-${warning.detail}`} className="grid grid-cols-[16px_minmax(0,1fr)] gap-x-2.5 gap-y-1 px-4 py-3">
            <Icon icon={TriangleAlert} className="mt-0.5 text-warn" />
            <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
              <b className="font-medium">{ruleTitle(i18n, warning.rule)}</b>
              <Tag>{t('modelExpert.warnings.code', { rule: warning.rule })}</Tag>
            </div>
            <p className="col-start-2 m-0 text-fg-2">{warning.detail}</p>
            {warning.why === '' ? null : <p className="col-start-2 m-0 text-xs text-fg-3">{t('modelExpert.warnings.why', { why: warning.why })}</p>}
          </li>
        ))}
      </ul>
    </Card>
  );
});
