// Step two: the recommendation. The library judged a list of models, each with an engine, against this
// PC (`pairs` of the product snapshot): the best pair first, up to three alternatives with the reason
// each is there, and the pairs that must be set up by hand. The step shows them and words their facts;
// it computes nothing. "Set up and start" asks the shell to install the engine, download the model and
// start it (`IbApi.pairs`), and from then on the step shows that job: its progress, its failure and the
// way on from it (`RecommendSetup.tsx`). "Choose manually" leads into today's engine, model and memory steps.
import { useState } from 'react';

import type { ProductSnapshot } from '../../api';
import type { PurposeId } from '../../api/pairs';
import { useApi } from '../../app/AppContext';
import { OptionCard, OptionGroup } from '../../components/domain/OptionCard';
import { Note } from '../../components/ui/Note';
import { useI18n } from '../../i18n/react';
import { wordsOfRejection } from '../engines/jobs';
import { planBuildWords } from '../engines/words';
import { pairOfId, readStarted, setUpIn, startedBy, startedStateOf } from '../recipes/interruptedSetup';
import type { Nav } from './nav';
import { EngineGroups } from './EngineGroups';
import { PairCard } from './PairCard';
import { OPENING_PURPOSE, OWN_CHOICE, choicesOf, chosenPair, engineGroupsOf, listOf, primaryOf, purposeOfPair, requestOf, usesProcessor } from './pairs';
import { judgedWords } from './pairWords';
import { RecommendSetup } from './RecommendSetup';
import { ByHand, Notes, NothingFits, PcLine, Purposes } from './RecommendParts';
import { setupViewOf } from './setupJob';
import { StepHead, StepShell, type Primary } from './StepShell';
import { usePlanBuild } from './usePlanBuild';

/** Step two: the recommended model and engine, or the setup that is under way. */
export function RecommendStep({ product, nav }: { readonly product: ProductSnapshot; readonly nav: Nav }) {
  const view = setupViewOf(product.jobs, nav.setup);
  return view.kind === 'choose' ? <RecommendChoice product={product} nav={nav} /> : <RecommendSetup product={product} nav={nav} view={view} />;
}

/** The words of each reason the button is off. */
const REASON = {
  unavailable: 'wizard.recommend.unavailable',
  by_hand: 'wizard.recommend.reason.byHand',
  place_unknown: 'wizard.recommend.reason.placeUnknown',
} as const;

/** The choice: the lists of the library, and the button that sets the chosen pair up. */
function RecommendChoice({ product, nav }: { readonly product: ProductSnapshot; readonly nav: Nav }) {
  const i18n = useI18n();
  const { t } = i18n;
  const api = useApi();
  // A setup the end of the app cut off is said, and its pair chosen, whichever list it is on.
  const rows = product.catalog.models.map((model) => ({ file: model.artifact, model_ref: model.model_ref }));
  const started = startedStateOf(readStarted(), product.jobs, setUpIn(product.pairs.lists, rows));
  const cut = started.kind === 'interrupted' ? pairOfId(product.pairs.lists, started.pair) : null;
  // A pair another screen sent the person here for is chosen, on the list it is on.
  const hint = nav.pairHint ?? cut?.id ?? null;
  const [purpose, setPurpose] = useState<PurposeId>(() => purposeOfPair(product, hint) ?? OPENING_PURPOSE);
  const [picked, setPicked] = useState<string | null>(hint);
  const [starting, setStarting] = useState(false);
  const [refusal, setRefusal] = useState<string | null>(null);
  const list = listOf(product, purpose);
  const { machine } = product.pairs;
  const choices = choicesOf(list);
  const chosen = chosenPair(list, picked);
  // "None of these": the person sets engine and model up by hand, the same way "Choose manually" leads.
  const own = picked === OWN_CHOICE && chosen !== null;
  const build = usePlanBuild(chosen, machine);
  const cpuBuild = usesProcessor(build) ? t('wizard.recommend.engineRoute.cpuBuild', { why: planBuildWords(i18n, build) }) : null;
  const judged = judgedWords(i18n, machine);

  const manually = (): void => {
    // The engine step starts on the engine of the pair that was shown, not on the ranking's own pick.
    nav.hintEngine(own ? null : (chosen?.backend ?? null));
    nav.go('engine');
  };
  const choice = primaryOf({ chosen, canSetUp: api.pairs !== undefined });
  const request = chosen === null ? null : requestOf(chosen);
  // The call returns the id of the job that carries the progress; the step then shows that job.
  const setUp = (): void => {
    if (request === null || api.pairs === undefined) return;
    setStarting(true);
    setRefusal(null);
    // The step stays busy once the job is answered: it is left when the snapshot carries the job, and a
    // second click in between would only be refused ("a setup is already running").
    api.pairs.setUp(request).then(startedBy(request.id, nav.setup.track), (rejection: unknown) => {
      setRefusal(wordsOfRejection(rejection));
      setStarting(false);
    });
  };
  const primary: Primary = own
    ? { label: t('wizard.recommend.own.continue'), onClick: manually }
    : choice.action === 'choose_manually'
      ? { label: t('wizard.recommend.chooseManually'), onClick: manually }
      : {
          label: t('wizard.recommend.setUp'),
          onClick: setUp,
          disabled: choice.disabled,
          busy: starting,
          reason: choice.reason === null ? undefined : t(REASON[choice.reason]),
          alternative: { label: t('wizard.recommend.chooseManually'), onClick: manually, disabled: starting },
        };

  return (
    <StepShell step="recommend" onGo={nav.go} onBack={nav.back} primary={primary}>
      <StepHead title={t('wizard.recommend.title')} lead={t('wizard.recommend.lead')} leadQuietWhenShort />
      <PcLine
        product={product}
        onDetails={() => {
          nav.go('check');
        }}
      />
      {judged === null ? null : <Note className="mb-4">{judged}</Note>}
      {cut === null ? null : (
        <Note tone="warn" className="mb-4" lead={cut.label}>
          {t('recipes.suggestions.interrupted')}
        </Note>
      )}
      <Purposes
        value={purpose}
        onChange={(next) => {
          setPurpose(next);
          setPicked(null);
        }}
      />
      {chosen === null ? (
        <NothingFits list={list} />
      ) : (
        <>
          <OptionGroup label={t('wizard.recommend.group')} value={own ? OWN_CHOICE : chosen.id} onValueChange={setPicked}>
            {choices.map((pair) => (
              <PairCard key={pair.id} pair={pair} machine={machine} chosen={!own && pair.id === chosen.id} top={pair.id === list.top?.id} cpuBuild={!own && pair.id === chosen.id ? cpuBuild : null} />
            ))}
            <OptionCard value={OWN_CHOICE} title={t('wizard.recommend.own.title')} description={t('wizard.recommend.own.description')} />
          </OptionGroup>
          <EngineGroups
            groups={engineGroupsOf(list)}
            machine={machine}
            chosen={chosen}
            cpuBuild={cpuBuild}
            projectUrl={(backend) => product.support.find((entry) => entry.backend === backend)?.project_url ?? null}
            onChoose={setPicked}
          />
          <ByHand pairs={list.manual} />
          <Notes list={list} basis={product.pairs.basis} machine={machine} />
        </>
      )}
      {chosen === null ? <ByHand pairs={list.manual} /> : null}
      {refusal === null || refusal === '' ? null : (
        <p role="alert" className="m-0 mt-4 text-xs text-bad-fg [overflow-wrap:anywhere]">
          {refusal}
        </p>
      )}
    </StepShell>
  );
}
