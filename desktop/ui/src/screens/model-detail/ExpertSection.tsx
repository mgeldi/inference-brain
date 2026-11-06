// The Expert view, below the Simple card and never moving it: the engine that reads the model file,
// the typed profile of the model, the raw arguments with the order in which sources win, the two
// names of the model, the findings of the model file and the context probe. Every setting an engine
// cannot take stays visible with its reason; every setting a raw argument holds is locked and says
// which. What is chosen here is staged on the page like the Simple choices and applied by the same
// bar; the engine (UI8) is the exception: it is chosen in its own card, saved by its own confirm
// through `set_model_engine`, and restarted only on a confirmed restart.
import { PrecedenceLadder } from '../../components/domain/PrecedenceLadder';
import { Card } from '../../components/ui/Card';
import { useI18n } from '../../i18n/react';
import { EngineCard } from './EngineCard';
import { Findings } from './expert/Findings';
import { IdentityCard } from './expert/IdentityCard';
import { MemoryRow } from './expert/MemoryRow';
import { ProbeCard } from './expert/ProbeCard';
import { otherLocked } from './expert/profile';
import { RawRow } from './expert/RawRow';
import { KvRow, OtherLockedRow, PlacementRow, ReasoningRow, SamplingRow, SlotsRow, SpeculativeRow, VisionRow } from './expert/rows';
import { viewOf } from './expert/view';
import type { ModelDetail } from './useModelDetail';

function Head({ title, lead, id }: { readonly title: string; readonly lead: string; readonly id: string }) {
  return (
    <div className="flex flex-wrap items-baseline gap-x-2.5 gap-y-0.5">
      <h2 id={id} className="m-0 text-sm font-semibold">
        {title}
      </h2>
      <span className="text-xs text-fg-3">{lead}</span>
    </div>
  );
}

export function ExpertSection({ detail }: { readonly detail: ModelDetail }) {
  const { t } = useI18n();
  // The facts are the page's one read (`useModelDetail`), the same answer the Simple view's presets
  // and thinking choice are built on.
  const view = viewOf(detail, detail.facts, detail.factsKnown);
  const locked = otherLocked(view.preview).map((knob) => knob.name);
  return (
    <section aria-label={t('modelDetail.mode.expert')} className="@container mt-8 grid gap-3">
      <Head id="md-expert-head" title={t('modelExpert.head.title')} lead={t('modelExpert.head.lead')} />
      <PrecedenceLadder
        heading={t('modelExpert.precedence.heading')}
        label={t('modelExpert.precedence.label')}
        steps={[
          t('modelExpert.precedence.raw'),
          t('modelExpert.precedence.expert'),
          t('modelExpert.precedence.preset'),
          t('modelExpert.precedence.engine'),
        ]}
      />
      <Findings warnings={view.preview?.warnings ?? []} />
      <div className="mt-5">
        <Head id="md-engine-head" title={t('modelDetail.engine.title')} lead={t('modelDetail.engine.lead')} />
      </div>
      <EngineCard detail={detail} />
      <Card id="md-profile" aria-label={t('modelExpert.profile.label')} className="divide-y divide-line">
        <MemoryRow detail={detail} />
        <PlacementRow view={view} />
        <KvRow view={view} />
        <SpeculativeRow view={view} />
        <SlotsRow view={view} />
        <ReasoningRow view={view} />
        <SamplingRow view={view} />
        <VisionRow view={view} />
        <OtherLockedRow view={view} names={locked} />
        <RawRow view={view} />
      </Card>
      <div className="mt-5">
        <Head id="md-identity-head" title={t('modelExpert.identity.title')} lead={t('modelExpert.identity.lead')} />
      </div>
      <IdentityCard detail={detail} />
      <div className="mt-5">
        <Head id="md-probe-head" title={t('modelExpert.probe.title')} lead={t('modelExpert.probe.lead')} />
      </div>
      <ProbeCard view={view} />
    </section>
  );
}
