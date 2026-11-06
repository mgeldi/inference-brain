// The head of the page: the title, one line of facts (how many builds work, what needs a hand) and
// the one way in that no row offers: adopt another build that is already on the PC, of any engine.
// Installing is a row's action (Install, Set up), so the head has no second door to it. The line is
// facts only: every number in it is counted from the rows below.
import { FolderOpen } from 'lucide-react';

import { Button } from '../../components/ui/Button';
import { StateLine } from '../../components/state/StateLine';
import { useI18n } from '../../i18n/react';
import { familyName } from './words';
import type { Overview } from './model';

interface EnginesHeadProps {
  readonly overview: Overview;
  readonly onAdopt: () => void;
}

export function EnginesHead({ overview, onAdopt }: EnginesHeadProps) {
  const i18n = useI18n();
  const { t, tn, format } = i18n;
  const { ready, needRepair, missing, updates } = overview;
  const names = missing.map((id) => familyName(i18n, id));
  const facts = [
    ...(needRepair > 0 ? [tn('engines.summary.repair', needRepair)] : []),
    ...(missing.length > 0 ? [t(missing.length === 1 ? 'engines.summary.missingOne' : 'engines.summary.missingMany', { names: format.list(names) })] : []),
    ...(updates > 0 ? [tn('engines.summary.updates', updates)] : []),
  ];
  return (
    <div className="mb-6 flex items-start gap-4 max-[699px]:flex-wrap">
      <div className="min-w-0">
        <h1 className="m-0 text-xl font-semibold">{t('engines.title')}</h1>
        <StateLine
          className="mt-1 tabular-nums"
          state={ready > 0 ? 'ready' : 'none'}
          label={ready > 0 ? tn('engines.summary.ready', ready) : t('engines.summary.none')}
          facts={facts}
        />
      </div>
      <div className="ml-auto flex flex-none items-center gap-1.5">
        <Button icon={FolderOpen} onClick={onAdopt}>
          {t('engines.head.adopt')}
        </Button>
      </div>
    </div>
  );
}

