// The setup wizard (wizard.html): seven full-window steps for the first run, from "what is on this PC"
// to "here is the address for your apps". Nothing is stored about where the person is (SET-009): a
// window that opens in the middle starts at the first step that is not done, read from the
// snapshots (`steps.ts`), and the person moves with the buttons from there. Every step uses the
// actions that already exist (install or adopt an engine, add a model file, edit a model, start it)
// and the pieces of the screens they belong to; nothing is forked.
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useLocation, useNavigate } from 'react-router';

import { useAppState } from '../../app/AppContext';
import { Skeleton } from '../../components/ui/Skeleton';
import { useI18n } from '../../i18n/react';
import { CheckStep } from './CheckStep';
import { DoneStep } from './DoneStep';
import { EngineStep } from './EngineStep';
import { LoadStep } from './LoadStep';
import { MemoryStep } from './MemoryStep';
import { ModelStep } from './ModelStep';
import { wizardAskOf, type Nav } from './nav';
import { RecommendStep } from './RecommendStep';
import { START_WAIT_MS, startStepOf, stateKnown } from './startStep';
import { NO_SETUP, type SetupMemory } from './setupJob';
import { fallbackModel, stepAfter, stepBefore, type StepId } from './steps';
import { useInstalls, useStarter } from './useWizardData';

function Waiting() {
  const { t } = useI18n();
  return (
    <div aria-busy="true" aria-label={t('wizard.loading')} className="grid max-w-[664px] gap-3 px-12 pt-9">
      <Skeleton className="h-7 w-2/3" />
      <Skeleton className="h-4 w-full" />
      <Skeleton className="h-48 w-full" />
    </div>
  );
}

/** The wizard. It draws nothing of the steps until the snapshots that say where to start are in. */
export function Wizard() {
  const product = useAppState((state) => state.product);
  const dashboard = useAppState((state) => state.dashboard);
  const connection = useAppState((state) => state.connection);
  // A screen that sends the person here for one pair opens the recommendation with it chosen,
  // so its setup is this one: the size and the time before the start, the progress, the cancel.
  const asked: unknown = useLocation().state;
  const navigate = useNavigate();
  const ask = useMemo(() => wizardAskOf(asked), [asked]);
  const [step, setStep] = useState<StepId | null>(ask === null ? null : ask.step);
  const [chosen, setChosen] = useState<string | null>(null);
  const [engineHint, setEngineHint] = useState<string | null>(null);
  const [engine, setEngine] = useState<string | null>(null);
  const [pairChoice, setPairChoice] = useState<string | null>(null);
  const [setup, setSetup] = useState<SetupMemory>(NO_SETUP);
  const scan = useInstalls();
  const starter = useStarter();

  // Where to start is decided once: the answer does not move under a person who is working. A
  // setup that is pending is placed by the product alone, and a daemon that is not there (`gone`) is
  // an answer; one that is only slow is waited for `START_WAIT_MS`, never longer, and then the step
  // is read from what the product says. A step chosen that way is chosen again, once, when the
  // state arrives, as long as the person has not moved on.
  const [waited, setWaited] = useState(false);
  const [early, setEarly] = useState(false);
  const moved = useRef(false);
  useEffect(() => {
    const timer = window.setTimeout(() => {
      setWaited(true);
    }, START_WAIT_MS);
    return () => {
      window.clearTimeout(timer);
    };
  }, []);
  const known = stateKnown({ product, dashboard, connection });
  useEffect(() => {
    if (step !== null) return;
    const start = startStepOf({ product, dashboard, connection }, waited);
    if (start === null) return;
    setStep(start);
    setEarly(!known);
  }, [step, product, dashboard, connection, waited, known]);
  useEffect(() => {
    if (!early || !known || moved.current) return;
    setEarly(false);
    const start = startStepOf({ product, dashboard, connection }, false);
    if (start !== null) setStep(start);
  }, [early, known, product, dashboard, connection]);

  const go = useCallback((to: StepId) => {
    moved.current = true;
    setStep(to);
  }, []);
  // An ask that arrives while the wizard is already open (the palette, from step 7) moves it too.
  useEffect(() => {
    if (ask !== null) go(ask.step);
  }, [ask, go]);
  const modelKey = chosen ?? (product === null ? null : fallbackModel({ product, dashboard, connection }));
  const nav = useMemo<Nav | null>(() => {
    if (step === null) return null;
    return {
      go,
      back: () => {
        // A screen that opened the setup on its own step: back is that screen, not step 1.
        if (ask !== null && step === ask.step) {
          void navigate(-1);
          return;
        }
        const before = stepBefore(step);
        if (before !== null) go(before);
      },
      next: () => {
        const after = stepAfter(step);
        if (after !== null) go(after);
      },
      modelKey,
      chooseModel: setChosen,
      pairHint: pairChoice ?? ask?.pair ?? null,
      engineHint,
      hintEngine: setEngineHint,
      engine,
      chooseEngine: setEngine,
      choosePair: (id) => {
        setPairChoice(id);
        go('recommend');
      },
      scan,
      starter,
      setup: {
        ...setup,
        track: (id) => {
          setSetup((before) => ({ ...before, tracked: id }));
        },
        dismiss: (id) => {
          setSetup({ tracked: null, dismissed: id });
        },
      },
    };
  }, [step, go, modelKey, engineHint, engine, pairChoice, scan, starter, setup, ask, navigate]);

  if (product === null || step === null || nav === null) return <Waiting />;
  switch (step) {
    case 'check':
      return <CheckStep product={product} nav={nav} />;
    case 'recommend':
      return <RecommendStep product={product} nav={nav} />;
    case 'engine':
      return <EngineStep product={product} nav={nav} />;
    case 'model':
      return <ModelStep product={product} nav={nav} />;
    case 'memory':
      return <MemoryStep nav={nav} />;
    case 'load':
      return <LoadStep product={product} nav={nav} />;
    case 'done':
      return <DoneStep product={product} nav={nav} />;
  }
}
