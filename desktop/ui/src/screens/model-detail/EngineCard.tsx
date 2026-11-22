// Which engine reads this model's file (UI8): a select of every registered runtime that can read
// it — managed, adopted, configured — each shown with its label and version; a runtime whose
// program is gone is listed disabled with "Program missing". A choice is saved by its own confirm,
// not by the staged bar: `set_model_engine` writes the row's engine keys, and the speed history
// starts fresh on the new engine — the confirm says so. A model that runs moves to the new engine
// only after a restart the person confirms, in the bar's own restart words.
import { useEffect, useState } from 'react';
import type { ReactNode } from 'react';

import { engineOptions, type EngineOption } from '../../api/engines';
import { useApi, useAppState, useStore } from '../../app/AppContext';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { Dialog, DialogBody, DialogContent, DialogFooter } from '../../components/ui/Dialog';
import { Select } from '../../components/ui/Select';
import { useI18n } from '../../i18n/react';
import { useStartModel } from '../preflight/PreflightProvider';
import { DEFAULT_PRESET, type SettledStart } from '../preflight/startFlow';
import { useRunAction } from '../models/jobs';
import { isRunning } from './restart';
import { restartText } from './words';
import { settled, type Settled } from './settled';

export const ENGINE_ID = 'md-engine';

/** The ids whose program this PC's engine facts report as gone; a window with no facts knows none. */
function useProgramMissing(): ReadonlyMap<string, boolean> {
  const api = useApi();
  const [missing, setMissing] = useState<ReadonlyMap<string, boolean>>(new Map());
  useEffect(() => {
    const engines = api.engines;
    if (engines === undefined) return undefined;
    let current = true;
    engines
      .facts()
      .then((facts) => {
        if (current) {
          setMissing(new Map(facts.builds.map((build) => [build.runtime_id, build.health.state === 'broken' && build.health.code === 'program_missing'])));
        }
      })
      .catch(() => undefined);
    return () => {
      current = false;
    };
  }, [api]);
  return missing;
}

export const EngineCard = settled(function EngineCard({ detail }: { readonly detail: Settled }): ReactNode {
  const i18n = useI18n();
  const { t } = i18n;
  const run = useRunAction();
  const start = useStartModel();
  const store = useStore();
  const product = useAppState((state) => state.product);
  const preset = useAppState((state) => state.dashboard?.status.preset ?? DEFAULT_PRESET);
  const { row } = detail;
  const programMissing = useProgramMissing();
  // The runtime the row runs on, as the catalog names it; the list's copy answers when the product snapshot is not read yet.
  const catalog = product?.catalog.models.find((candidate) => candidate.key === row.key);
  const currentRuntime = catalog?.runtime_id ?? row.backend_runtime;
  const options = engineOptions(row, currentRuntime, product?.runtimes ?? [], product?.support ?? [], programMissing);
  const busy = detail.apply.busy;
  const [chosen, setChosen] = useState<EngineOption | null>(null);
  const [restarting, setRestarting] = useState<EngineOption | null>(null);
  const [pending, setPending] = useState(false);
  const held = busy || pending;
  if (restarting !== null && !detail.running) setRestarting(null);

  /** `passes`: the daemon refused and nothing changed, so the toast leaves after the hold. */
  const refuse = (words: string, passes = false): void => {
    store.dispatch({
      kind: 'toast',
      toast: {
        kind: 'bad',
        title: 'modelDetail.engine.refused',
        description: words === '' ? 'modelDetail.engine.refusedNone' : 'models.refused.reason',
        values: { model: detail.name, reason: words },
        ...(passes ? { passes: true } : {}),
      },
    });
  };

  const switchTo = async (option: EngineOption): Promise<void> => {
    setPending(true);
    const outcome = await run({ action: 'set_model_engine', key: row.key, runtime: option.id });
    setPending(false);
    setChosen(null);
    if (!outcome.ok) {
      refuse(outcome.words);
      return;
    }
    // The engine is in the catalog now. A model that runs moves only on a restart the person
    // confirms: the dialog of that asks, in the bar's restart words, and says the save itself — a
    // toast under the modal dialog would be read by nobody. A model that does not run gets the toast.
    const current = store.getState();
    if (current.connection === 'connected' && isRunning(current.dashboard, row.key)) {
      setRestarting(option);
      return;
    }
    store.dispatch({
      kind: 'toast',
      toast: {
        kind: 'good',
        title: 'modelDetail.engine.applied',
        description: 'modelDetail.engine.appliedNext',
        values: { model: detail.name, engine: option.label },
      },
    });
  };

  const finishRestart = (result: SettledStart): void => {
    const model = detail.name;
    if (result.kind === 'fallback') {
      store.dispatch({ kind: 'toast', toast: { kind: 'warn', title: 'modelDetail.applied.saved', description: 'models.refused.reason', values: { model, reason: result.words } } });
    } else if (result.kind === 'unchanged') {
      store.dispatch({ kind: 'toast', toast: { kind: 'good', title: 'modelDetail.applied.saved', description: 'modelDetail.applied.savedBody', values: { model } } });
    } else {
      store.dispatch({ kind: 'toast', toast: { kind: 'good', title: 'modelDetail.applied.title', description: 'modelDetail.applied.body', values: { model } } });
    }
  };

  const restart = async (): Promise<void> => {
    setPending(true);
    const result = await start({ kind: 'restart_if_current', model: row.key, preset, port: null, onRetrySettled: finishRestart });
    setPending(false);
    setRestarting(null);
    if (result.kind === 'refused') refuse(result.words, true);
    else if (result.kind !== 'blocked') finishRestart(result);
  };

  return (
    <div className="grid gap-3">
      <Card id={ENGINE_ID} aria-label={t('modelDetail.engine.title')} className="p-4">
        <div className="grid gap-2">
          <Select
            label={t('modelDetail.engine.label')}
            value={currentRuntime}
            entries={options.map((option) => ({
              value: option.id,
              label: option.label,
              meta: option.programMissing ? t('modelDetail.engine.missing') : option.version,
              disabled: option.programMissing || held,
            }))}
            onValueChange={(id) => {
              const option = options.find((candidate) => candidate.id === id);
              if (option === undefined || option.current || option.programMissing) return;
              setChosen(option);
            }}
            disabled={held}
          />
          <p className="m-0 text-xs leading-5 text-fg-3">{t('modelDetail.engine.hint')}</p>
        </div>
      </Card>
      <Dialog open={chosen !== null} onOpenChange={(open) => { if (!open) setChosen(null); }}>
        <DialogContent
          title={t('modelDetail.engine.confirmTitle')}
          description={chosen === null ? undefined : t('modelDetail.engine.confirmBody', { engine: chosen.label })}
        >
          <DialogFooter>
            <Button variant="ghost" disabled={pending} onClick={() => { setChosen(null); }}>
              {t('modelDetail.engine.cancel')}
            </Button>
            <Button
              variant="primary"
              busy={pending}
              onClick={() => {
                if (chosen !== null) void switchTo(chosen);
              }}
            >
              {t('modelDetail.engine.confirmRun')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
      <Dialog open={restarting !== null} onOpenChange={(open) => { if (!open) setRestarting(null); }}>
        <DialogContent title={t('modelDetail.engine.restartTitle')} description={t('modelDetail.engine.restartBody')}>
          <DialogBody>
            <p className="m-0 text-sm text-fg-2">{restartText(i18n, detail.restart, detail.savesConversation)}</p>
          </DialogBody>
          <DialogFooter>
            <Button variant="ghost" disabled={pending} onClick={() => { setRestarting(null); }}>
              {t('modelDetail.engine.restartLater')}
            </Button>
            <Button
              variant="primary"
              busy={pending}
              onClick={() => {
                void restart();
              }}
            >
              {t('modelDetail.bar.apply')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
});
