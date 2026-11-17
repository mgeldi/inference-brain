// The Expert controls above the Simple card: the engine that reads the model file,
// the typed profile of the model, the raw arguments with the order in which sources win, the two
// names of the model, the findings of the model file and the context probe. Every setting an engine
// cannot take stays visible with its reason; every setting a raw argument holds is locked and says
// which. What is chosen here is staged on the page like the Simple choices and applied by the same
// bar; the engine (UI8) is the exception: it is chosen in its own card, saved by its own confirm
// through `set_model_engine`, and restarted only on a confirmed restart.
import { memo, useMemo } from 'react';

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
import { useSettled } from './settled';
import type { ModelDetail } from './useModelDetail';

const Head = memo(function Head({ title, lead, id }: { readonly title: string; readonly lead: string; readonly id: string }) {
  return (
    <div className="flex flex-wrap items-baseline gap-x-2.5 gap-y-0.5">
      <h2 id={id} className="m-0 text-sm font-semibold">
        {title}
      </h2>
      <span className="text-xs text-fg-3">{lead}</span>
    </div>
  );
});

/** Which source wins, in words. It says the same for every step of the slider. */
const Ladder = memo(function Ladder() {
  const { t } = useI18n();
  return (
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
  );
});

const NO_WARNINGS: readonly never[] = [];

/**
 * Of the page this draws for every step of the memory slider only the memory's own row and the probe
 * card, which show the staged memory. The rest is built from the part of the page a step leaves as it
 * was (`settled.ts`), and its sections are not drawn again for a step.
 */
export function ExpertSection({ detail }: { readonly detail: ModelDetail }) {
  const { t } = useI18n();
  const page = useSettled(detail);
  const expert = detail.staged.expert;
  // The facts are the page's one read (`useModelDetail`), the same answer the Simple view's presets
  // and thinking choice are built on.
  const view = useMemo(() => viewOf(page, expert, page.facts, page.factsKnown), [page, expert]);
  const locked = useMemo(() => otherLocked(view.preview).map((knob) => knob.name), [view.preview]);
  return (
    <section aria-label={t('modelDetail.mode.expert')} className="@container mt-8 grid gap-3">
      <Head id="md-expert-head" title={t('modelExpert.head.title')} lead={t('modelExpert.head.lead')} />
      <Ladder />
      <Findings warnings={view.preview?.warnings ?? NO_WARNINGS} />
      <div className="mt-5">
        <Head id="md-engine-head" title={t('modelDetail.engine.title')} lead={t('modelDetail.engine.lead')} />
      </div>
      <EngineCard detail={page} />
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
      <IdentityCard detail={page} />
      <div className="mt-5">
        <Head id="md-probe-head" title={t('modelExpert.probe.title')} lead={t('modelExpert.probe.lead')} />
      </div>
      <ProbeCard view={view} staged={detail.staged.context} />
    </section>
  );
}
