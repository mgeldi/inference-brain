// The recommendation by engine, below the lists of the step: for each engine the library listed, its
// recommended pair and its alternatives as the same cards, in the same radio group, so that choosing one
// is choosing an alternative. Engines and order are the library's; the pairs the list above already
// shows are not shown twice. The project page link is the one of the Engines screen.
import type { Pair, PairMachine } from '../../api';
import { OptionGroup } from '../../components/domain/OptionCard';
import { useI18n } from '../../i18n/react';
import { backendName } from './engineWords';
import type { EngineGroup } from './pairs';
import { PairCard } from './PairCard';

export function EngineGroups(props: {
  readonly groups: readonly EngineGroup[];
  readonly machine: PairMachine | null;
  readonly chosen: Pair;
  readonly cpuBuild: string | null;
  readonly projectUrl: (backend: string) => string | null;
  readonly onChoose: (id: string) => void;
}) {
  const i18n = useI18n();
  const { t } = i18n;
  const { groups, machine, chosen, cpuBuild, projectUrl, onChoose } = props;
  if (groups.length === 0) return null;
  return (
    <section className="mt-6" aria-label={t('wizard.recommend.byEngine.title')}>
      <h2 className="m-0 mb-2 text-md font-semibold">{t('wizard.recommend.byEngine.title')}</h2>
      {groups.map((group) => {
        const engine = backendName(i18n, group.backend);
        const url = projectUrl(group.backend);
        return (
          <div key={group.backend} className="mb-4" data-engine={group.backend}>
            <h3 className="m-0 mb-2 flex items-baseline gap-3 text-md font-medium">
              {engine}
              {url === null ? null : (
                <a href={url} rel="noopener noreferrer" aria-label={t('engines.projectPage.label', { engine })} className="shrink-0 text-xs font-normal underline">
                  {t('engines.projectPage.link')}
                </a>
              )}
            </h3>
            <OptionGroup label={t('wizard.recommend.byEngine.group', { engine })} value={chosen.id} onValueChange={onChoose}>
              {group.pairs.map((pair) => (
                <PairCard key={pair.id} pair={pair} machine={machine} chosen={pair.id === chosen.id} top={false} cpuBuild={pair.id === chosen.id ? cpuBuild : null} />
              ))}
            </OptionGroup>
          </div>
        );
      })}
    </section>
  );
}
