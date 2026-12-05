// Step three: the engine. Every engine the product has an adapter for is a card, in the order the
// library worked out for this PC (`engine_ranking`): the first one that can be used is recommended,
// each card says why it stands where it does and how it gets onto the PC, and one that cannot be
// used here stays in the list with the reason. What the primary button does follows the route of
// the chosen card: an install is the Engines screen's own (`useControl`: the tested version is
// looked up, installed with progress and cancel, and the toast says how it ended), an engine the
// person already has is adopted where it stands through the same dialog Engines uses, and a guided
// setup is the Engines screen's.
import { Download, FolderOpen, Pin, Route as RouteIcon } from 'lucide-react';
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { useNavigate } from 'react-router';

import type { InstallPlan, ProductSnapshot } from '../../api';
import { useApi, useStore } from '../../app/AppContext';
import { ENGINES } from '../../app/routes';
import { LockedOption, OptionCard, OptionGroup } from '../../components/domain/OptionCard';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { Icon } from '../../components/ui/Icon';
import { Note } from '../../components/ui/Note';
import { Tag } from '../../components/ui/Tag';
import type { I18n } from '../../i18n';
import { useI18n } from '../../i18n/react';
import { MIDDLE_DOT } from '../../lib/symbols';
import { AdoptDialog } from '../engines/AdoptDialog';
import type { BuildCompute } from '../../api/engines';
import { useControl } from '../engines/control';
import type { Fault } from '../engines/faults';
import { InstallProgress } from '../engines/InstallProgress';
import { sourceOf } from '../engines/plan';
import { useFacts } from '../engines/useFacts';
import { computeWhy, pinnedVersionOf, planBuildName, planBuildWords, switchLabel } from '../engines/words';
import { bytesText } from '../models/words';
import { adoptableBackends, hasIncompatibleGpu } from '../engines/model';
import { actionOf, engineCards, firstChoice, installable, installInstead, LLAMA, type EngineCard } from './engines';
import { backendName, becauseWords, cardDescription, cardName, cardNotes, routeWords, whyWords } from './engineWords';
import { adoptablePrograms } from './found';
import type { Nav } from './nav';
import { offBecause, StepHead, StepShell, type Primary } from './StepShell';
import { engineTier } from '../../lib/engineTier';

type PlanState =
  | { readonly kind: 'finding' }
  | { readonly kind: 'ready'; readonly plan: InstallPlan }
  | { readonly kind: 'failed'; readonly words: string; readonly fault: Fault | null };

const ROW_KEY = 'wizard:';

/** Why the tested version could not be looked up: the cause in words when the product named one (a driver too old for Strata), else what it said. */
function refusalWords(i18n: I18n, plan: Extract<PlanState, { readonly kind: 'failed' }>): string {
  if (plan.fault !== null) return i18n.dynamic(plan.fault.key, plan.fault.values);
  return plan.words === '' ? i18n.t('wizard.engine.failedNone') : i18n.t('wizard.engine.failed', { words: plan.words });
}

/** The tags of an engine that installs by itself: the version this release has tried, the build, and what the download weighs. */
function Tags({ plan }: { readonly plan: PlanState | undefined }) {
  const i18n = useI18n();
  const { t } = i18n;
  if (plan === undefined || plan.kind === 'failed') return null;
  if (plan.kind === 'finding') return <Tag>{t('wizard.engine.finding')}</Tag>;
  const source = sourceOf(plan.plan);
  const build = plan.plan.build ?? null;
  return (
    <>
      <Tag>
        <Icon icon={Pin} size={12} />
        {t('wizard.engine.tested', { version: plan.plan.version })}
      </Tag>
      {source.kind === 'python' ? <Tag>{t('wizard.engine.python')}</Tag> : null}
      {build === null ? null : <Tag data-build={build.kind}>{planBuildName(i18n, build)}</Tag>}
      {plan.plan.known_download_bytes === null ? null : <Tag>{bytesText(plan.plan.known_download_bytes, i18n)}</Tag>}
    </>
  );
}

/** The tag of a card that says how the engine gets onto the PC, for the routes that are a step of the product's. */
function RouteTag({ card }: { readonly card: EngineCard }) {
  const i18n = useI18n();
  if (card.route.kind !== 'automatic' && card.route.kind !== 'guided') return null;
  const words = routeWords(i18n, card.route, cardName(i18n, card));
  if (words === null) return null;
  return (
    <Tag data-route={card.route.kind}>
      <Icon icon={card.route.kind === 'automatic' ? Download : RouteIcon} size={12} />
      {words}
    </Tag>
  );
}

/** What a card says under its name: the description, why it stands where it does, what to know, which build gets installed and why, and how it gets here. */
function Body({ card, plan, compute }: { readonly card: EngineCard; readonly plan: PlanState | undefined; readonly compute: BuildCompute | null }) {
  const i18n = useI18n();
  const why = whyWords(i18n, card.reasons);
  const processor = computeWhy(i18n, compute);
  const notes = cardNotes(i18n, card);
  const build = card.installed === null && plan?.kind === 'ready' ? (plan.plan.build ?? null) : null;
  const refused = card.installed === null && plan?.kind === 'failed' ? refusalWords(i18n, plan) : null;
  const adopt = card.installed === null && card.route.kind === 'adopt' ? routeWords(i18n, card.route, cardName(i18n, card)) : null;
  return (
    <span className="grid gap-1.5">
      <span>{cardDescription(i18n, card)}</span>
      {why.length === 0 ? null : (
        <span className="text-fg-3" data-why={card.backend}>
          <b className="font-medium text-fg-2">{i18n.t('wizard.engine.why.label')}</b> {why.join(` ${MIDDLE_DOT} `)}
        </span>
      )}
      {notes.length === 0 ? null : (
        <span className="text-fg-3" data-note={card.backend}>
          <b className="font-medium text-fg-2">{i18n.t('wizard.engine.note.label')}</b> {notes.join(` ${MIDDLE_DOT} `)}
        </span>
      )}
      {processor === null ? null : (
        <span className="text-fg-3" data-compute={card.backend}>
          <b className="font-medium text-fg-2">{i18n.t('engines.compute.lead')}</b> {processor}
        </span>
      )}
      {refused === null ? null : (
        <span className="text-fg-3" data-refused={card.backend}>
          <b className="font-medium text-fg-2">{i18n.t('engines.plan.noPlanTitle')}</b> {refused}
        </span>
      )}
      {build === null ? null : (
        <span className="text-fg-3" data-build-why={card.backend}>
          <b className="font-medium text-fg-2">{i18n.t('engines.planBuild.label')}</b> {planBuildWords(i18n, build)}
        </span>
      )}
      {adopt === null ? null : (
        <span className="flex items-start gap-1.5 text-fg-2" data-route="adopt">
          <Icon icon={FolderOpen} size={12} className="mt-1 flex-none" />
          {adopt}
        </span>
      )}
    </span>
  );
}

/** The tag of a card that is not installed: the pair's engine when there is one ("From the recommendation", or "Recommended" where it is also the ranking's pick), else the ranking's pick. */
function pickTag(card: EngineCard, hint: string | null, t: I18n['t']): ReactNode {
  if (hint !== null) return card.backend !== hint ? undefined : <Tag strong>{t(card.recommended ? 'wizard.engine.recommended' : 'wizard.engine.fromRecommendation')}</Tag>;
  return card.recommended ? <Tag strong>{t('wizard.engine.recommended')}</Tag> : undefined;
}

/** The compact tag of a preview engine, with what the tier means as its title. */
function TierTag({ backend }: { readonly backend: string }) {
  const { t } = useI18n();
  if (engineTier(backend) !== 'preview') return null;
  return (
    <Tag data-tier="preview" title={t('engines.tier.previewHint')}>
      {t('engines.tier.preview')}
    </Tag>
  );
}

function EngineOption({ card, plan, compute, hint }: { readonly card: EngineCard; readonly plan: PlanState | undefined; readonly compute: BuildCompute | null; readonly hint: string | null }) {
  const i18n = useI18n();
  const { t } = i18n;
  const title = cardName(i18n, card);
  if (!card.selectable) {
    return (
      <LockedOption
        value={card.backend}
        density="roomy"
        title={title}
        aside={<Tag missing>{t(card.incompatibleGpu ? 'engines.status.incompatible' : 'wizard.engine.unavailable')}</Tag>}
        description={cardDescription(i18n, card)}
        tags={<TierTag backend={card.backend} />}
        whyNotLead={t('wizard.engine.unavailableLead')}
        why={card.incompatibleGpu ? t('engines.fault.basalt_gpu_incompatible') : becauseWords(i18n, card.route)}
      />
    );
  }
  return (
    <OptionCard
      value={card.backend}
      density="roomy"
      title={title}
      aside={card.installed !== null ? <Tag>{t('wizard.engine.installed')}</Tag> : pickTag(card, hint, t)}
      description={<Body card={card} plan={plan} compute={compute} />}
      tags={
        card.installed !== null ? (
          // An engine of the configuration whose version no file states has none to show.
          <>
            <TierTag backend={card.backend} />
            {card.installed.version === '' ? null : (
              <Tag>
                <Icon icon={Pin} size={12} />
                {card.installed.version}
              </Tag>
            )}
          </>
        ) : (
          <>
            <TierTag backend={card.backend} />
            {plan?.kind === 'failed' ? null : <RouteTag card={card} />}
            {card.route.kind === 'automatic' ? <Tags plan={plan} /> : null}
          </>
        )
      }
    />
  );
}

/** What the primary button of the step says and does for the chosen card. */
function primaryOf(args: {
  readonly card: EngineCard | null;
  readonly busy: boolean;
  readonly waiting: boolean;
  readonly labels: Readonly<Record<'install' | 'installing' | 'next' | 'adopt' | 'guided' | 'blocked', string>>;
  readonly blockedReason: string;
  /** Why "Install" waits: the plan of the chosen engine is not ready yet, or could not be made. */
  readonly waitReason: string;
  /** Why the other ways wait: an install runs. */
  readonly busyReason: string;
  readonly on: Readonly<Record<'install' | 'next' | 'adopt' | 'guided', () => void>>;
  readonly alternative: Primary['alternative'];
}): Primary {
  const { card, busy, waiting, labels, on } = args;
  const action = card === null ? 'blocked' : actionOf(card);
  const base = ((): Primary => {
    switch (action) {
      case 'continue':
        return { label: labels.next, onClick: on.next };
      case 'install':
        return { label: busy ? labels.installing : labels.install, onClick: on.install, busy, ...offBecause(waiting ? args.waitReason : null) };
      case 'adopt':
        return { label: labels.adopt, onClick: on.adopt, ...offBecause(busy ? args.busyReason : null) };
      case 'guided':
        return { label: labels.guided, onClick: on.guided, ...offBecause(busy ? args.busyReason : null) };
      default:
        return { label: labels.blocked, onClick: on.next, disabled: true, reason: args.blockedReason };
    }
  })();
  return args.alternative === undefined ? base : { ...base, alternative: args.alternative };
}

/** The buttons under the list: a program the scan found, as a shortcut, and the way to choose one's own. */
function Shortcuts(props: {
  readonly programs: readonly { readonly path: string; readonly backend: string }[];
  readonly adoptsAlready: boolean;
  readonly busy: boolean;
  readonly onAdopt: (backend: string, program: string) => void;
  readonly backendToAdopt: string | null;
}) {
  const i18n = useI18n();
  const { t } = i18n;
  return (
    <div className="mt-4 flex flex-wrap items-center gap-2">
      {props.programs.map((program) => (
        <Button
          key={`${program.backend}:${program.path}`}
          size="sm"
          variant="ghost"
          icon={FolderOpen}
          disabled={props.busy}
          onClick={() => {
            props.onAdopt(program.backend, program.path);
          }}
        >
          {program.backend === LLAMA ? t('wizard.engine.adoptFound') : t('wizard.engine.adoptFoundEngine', { engine: backendName(i18n, program.backend) })}
        </Button>
      ))}
      {props.adoptsAlready || props.backendToAdopt === null ? null : (
        <Button
          size="sm"
          variant="ghost"
          icon={FolderOpen}
          disabled={props.busy}
          onClick={() => {
            if (props.backendToAdopt !== null) props.onAdopt(props.backendToAdopt, '');
          }}
        >
          {t('wizard.engine.adopt')}
        </Button>
      )}
    </div>
  );
}

/** What the order of the cards rests on, and the recipe files that could not be read. */
function Basis({ product }: { readonly product: ProductSnapshot }) {
  const { t, tn } = useI18n();
  const { basis, skipped } = product.engine_ranking;
  return (
    <>
      <p className="mt-3 mb-0 text-xs text-fg-3">{t(`wizard.engine.basis.${basis === 'unknown' ? 'declared' : basis}`)}</p>
      {skipped.length === 0 ? null : <p className="mt-1 mb-0 text-xs text-fg-3">{tn('wizard.engine.skipped', skipped.length)}</p>}
    </>
  );
}

/** Step three: choose and install an engine. */
export function EngineStep({ product, nav }: { readonly product: ProductSnapshot; readonly nav: Nav }) {
  const i18n = useI18n();
  const { t } = i18n;
  const store = useStore();
  const api = useApi();
  const navigate = useNavigate();
  const control = useControl();
  const cards = engineCards(product);
  // Where each installed build runs, as the engine facts say (a build that runs on the processor although the PC has a card).
  const watch = product.runtimes.map((runtime) => `${runtime.id}@${runtime.version}@${runtime.program}`).join(' ');
  const { facts, reload } = useFacts(api, watch);
  const computeOf = (target: EngineCard | null): BuildCompute | null =>
    target?.installed == null ? null : (facts?.builds.find((fact) => fact.runtime_id === target.installed?.id)?.compute ?? null);
  const [picked, setPicked] = useState<string | null>(null);
  const [plans, setPlans] = useState<Readonly<Record<string, PlanState>>>({});
  const [busy, setBusy] = useState(false);
  /** The dialog is open, on this engine and with this program (empty: the person chooses). */
  const [adopting, setAdopting] = useState<{ readonly backend: string; readonly program: string } | null>(null);
  // The pair's engine counts as a hint only while the step can start on it.
  const hint = cards.some((entry) => entry.backend === nav.engineHint && entry.selectable) ? nav.engineHint : null;
  const chosen = cards.find((entry) => entry.backend === picked && entry.selectable)?.backend ?? firstChoice(cards, hint);
  const card = cards.find((candidate) => candidate.backend === chosen) ?? null;
  const job = control.jobOf(`${ROW_KEY}${chosen ?? ''}`);
  const targets = adoptableBackends(product);
  const canAdopt = (backend: string | null): boolean => targets.some((target) => target.backend === backend);
  const programs = nav.scan.state === 'ready' ? adoptablePrograms(nav.scan.installs).filter((program) => canAdopt(program.backend)) : [];
  const instead = installInstead(cards, card);

  // The tested version of every engine that installs by itself is looked up once, so that each card says what it would install.
  const asked = useRef(new Set<string>());
  const { findPlan } = control;
  const wanted = installable(cards).join(' ');
  useEffect(() => {
    for (const backend of wanted === '' ? [] : wanted.split(' ')) {
      if (asked.current.has(backend)) continue;
      asked.current.add(backend);
      setPlans((before) => ({ ...before, [backend]: { kind: 'finding' } }));
      void findPlan(backend).then((result) => {
        setPlans((before) => ({ ...before, [backend]: result.ok ? { kind: 'ready', plan: result.plan } : { kind: 'failed', words: result.words, fault: result.fault } }));
      });
    }
  }, [wanted, findPlan]);

  const planned = chosen === null ? undefined : plans[chosen];
  /** Installs the tested version of `target`, which becomes the chosen card. */
  const install = async (target: EngineCard): Promise<void> => {
    const plan = plans[target.backend];
    if (!target.selectable || plan?.kind !== 'ready') return;
    setPicked(target.backend);
    setBusy(true);
    // A press while an install of this engine is under way does nothing (`control.install` answers `false`,
    // synchronously keyed by the engine): the first press owns `busy`.
    if (!(await control.install(plan.plan, `${ROW_KEY}${target.backend}`, cardName(i18n, target), null))) return;
    setBusy(false);
    // The product snapshot of the end of the job is in the store: an engine that is there is the step done.
    const after = store.getState().product ?? product;
    if (!hasIncompatibleGpu(after, target.backend) && after.runtimes.some((runtime) => runtime.backend === target.backend)) {
      nav.chooseEngine(target.backend);
      nav.next();
    }
  };
  /** Installs the build that would use the graphics card beside the one that runs on the processor; the old one is kept. */
  const switchBuild = async (target: EngineCard, offer: { readonly variant: string; readonly kept: boolean }): Promise<void> => {
    setBusy(true);
    const installed = target.installed;
    if (offer.kept && installed !== null) {
      // The build is the revision the registration kept: going to it is the roll back.
      await control.restore(installed.id, cardName(i18n, target), installed.previous.at(-1)?.version ?? '');
    } else {
      const found = await control.findPlan(target.backend, offer.variant);
      // The switch is a revision of the build that is installed, when this app installed it.
      const own = installed?.ownership === 'managed' ? installed.id : null;
      if (found.ok) await control.install(found.plan, `${ROW_KEY}${target.backend}`, cardName(i18n, target), own);
    }
    setBusy(false);
    await reload();
  };
  const compute = computeOf(card);
  const switchTo = compute?.switch ?? null;
  const switchWords = switchLabel(i18n, compute);
  const waiting = card !== null && card.installed === null && planned?.kind !== 'ready';
  const adoptsChosen = card !== null && actionOf(card) === 'adopt';

  const primary = primaryOf({
    card,
    busy,
    waiting,
    labels: {
      install: t('wizard.engine.install'),
      installing: t('wizard.engine.installing'),
      next: t('wizard.engine.next'),
      adopt: t('wizard.engine.adoptRoute'),
      guided: t('wizard.engine.guided'),
      blocked: t('wizard.engine.blocked'),
    },
    blockedReason: cards.length === 0 ? t('wizard.engine.noRanking') : t('wizard.engine.noneUsable'),
    waitReason: planned?.kind === 'failed' ? t('wizard.engine.planFailedReason') : t('wizard.engine.planWaitingReason'),
    busyReason: t('wizard.engine.busyReason'),
    on: {
      install: () => {
        if (card !== null) void install(card);
      },
      next: () => {
        // The model step shows the pairs of the engine the person went on with first.
        if (chosen !== null) nav.chooseEngine(chosen);
        nav.next();
      },
      adopt: () => {
        // The program the scan found for this engine, when it found one, is what the dialog starts with.
        if (chosen !== null) setAdopting({ backend: chosen, program: programs.find((program) => program.backend === chosen)?.path ?? '' });
      },
      guided: () => {
        void navigate(ENGINES.path);
      },
    },
    alternative:
      instead !== null
        ? {
            label: t('wizard.engine.installInstead', { engine: cardName(i18n, instead) }),
            onClick: () => {
              void install(instead);
            },
            disabled: busy || plans[instead.backend]?.kind !== 'ready',
          }
        : card !== null && switchTo !== null && switchWords !== null
          ? {
              label: switchWords,
              onClick: () => {
                void switchBuild(card, switchTo);
              },
              disabled: busy,
            }
          : undefined,
  });

  return (
    <StepShell step="engine" onGo={nav.go} onBack={nav.back} backDisabled={busy} primary={primary}>
      <StepHead title={t('wizard.engine.title')} lead={t('wizard.engine.lead')} />
      {/* Above the list, where the person is looking: with six engines the way out of a download of minutes would be below the fold. */}
      {job === null ? null : (
        <Card className="mb-4 [&>*]:border-b-0">
          <InstallProgress
            job={job}
            onCancel={(running) => {
              control.cancel(running.id);
            }}
          />
        </Card>
      )}
      {cards.length === 0 ? (
        <Note>{t('wizard.engine.noRanking')}</Note>
      ) : (
        <OptionGroup label={t('wizard.engine.group')} value={chosen ?? ''} disabled={busy} onValueChange={setPicked}>
          {cards.map((entry) => (
            <EngineOption key={entry.backend} card={entry} plan={plans[entry.backend]} compute={computeOf(entry)} hint={hint} />
          ))}
        </OptionGroup>
      )}
      {cards.length === 0 ? null : <Basis product={product} />}
      <Shortcuts
        programs={programs.filter((program) => !(adoptsChosen && program.backend === chosen))}
        adoptsAlready={adoptsChosen}
        busy={busy}
        backendToAdopt={canAdopt(chosen) ? chosen : targets[0]?.backend ?? null}
        onAdopt={(backend, program) => {
          setAdopting({ backend, program });
        }}
      />
      {adopting === null || !canAdopt(adopting.backend) ? null : (
        <AdoptDialog
          targets={targets}
          backend={adopting.backend}
          initialProgram={adopting.program}
          pinnedVersion={(backend) => pinnedVersionOf(facts, backend)}
          onAdopt={control.adopt}
          onClose={() => {
            setAdopting(null);
          }}
          onCloseAutoFocus={(event) => {
            event.preventDefault();
            document.querySelector<HTMLElement>('main button')?.focus();
          }}
        />
      )}
    </StepShell>
  );
}
