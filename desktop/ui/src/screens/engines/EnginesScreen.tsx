// The Engines screen (engines.html): every engine the product knows, as a group with its builds
// beneath, how far each is tested, and what can be done about it with the actions that exist:
// install the tested version, adopt one that is already on the PC, update, repair, roll back,
// remove. What it shows is what the daemon serves: the registered runtimes and the support matrix
// from the product snapshot, which engines run from the dashboard, and, when the daemon has them,
// the engine facts (tested, broken, pinned, offers). Nothing here works on a file itself.
import { Cpu } from 'lucide-react';
import { useLocation } from 'react-router';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import type { InstallPlan, JobSnapshot } from '../../api';
import type { BuildSwitch } from '../../api/engines';
import { useApi, useAppState, useDashboard } from '../../app/AppContext';
import { EmptyState } from '../../components/ui/EmptyState';
import { Note } from '../../components/ui/Note';
import { Skeleton } from '../../components/ui/Skeleton';
import { useI18n } from '../../i18n/react';
import { AdoptDialog, type AdoptTarget } from './AdoptDialog';
import { BuildTable } from './BuildTable';
import { copyText } from './clipboard';
import { useControl } from './control';
import { EnginesHead } from './EnginesHead';
import { FamilyStrip } from './FamilyStrip';
import { LAYOUT } from './layout';
import {
  displayNames,
  adoptableBackends,
  overview as overviewOf,
  runningInstall,
  type Build,
  type Missing,
  type Overview,
  type Row,
} from './model';
import { MoveDialog } from './MoveDialog';
import { moveTarget } from './moveModels';
import { PlanDialog, type PlanRequest } from './PlanDialog';
import { offersOf, offersState, type OffersState } from './offers';
import { RemoveDialog } from './RemoveDialog';
import { repairByReinstall, type PrimaryKind } from './rowActions';
import { requestOf } from './request';
import { SidePanel } from './SidePanel';
import { useFacts } from './useFacts';
import { familyName, pinnedVersionOf } from './words';

/** The row the side panel shows when none was chosen: what needs a hand first, else the first. */
function firstToShow(overview: Overview): Row | null {
  const rows = overview.families.flatMap((family) => family.rows);
  return (
    rows.find((row) => row.kind === 'build' && row.status === 'broken') ??
    rows.find((row) => row.kind === 'missing') ??
    rows[0] ??
    null
  );
}

function Skeletons() {
  return (
    <div aria-hidden="true" className={LAYOUT}>
      <div className="grid gap-px overflow-hidden rounded-xl border border-line bg-surface p-4">
        {[0, 1, 2, 3, 4, 5].map((index) => (
          <Skeleton key={index} className="my-2 h-8 w-full" />
        ))}
      </div>
      <Skeleton className="h-[320px] w-full rounded-xl" />
    </div>
  );
}

export function EnginesScreen() {
  const i18n = useI18n();
  const { t } = i18n;
  const api = useApi();
  const product = useAppState((state) => state.product);
  const dashboard = useDashboard('status', 'models');
  const connection = useAppState((state) => state.connection);
  const control = useControl();
  // A build installed beside another of the same version (a switch) changes the folder, not the version.
  const watch = useMemo(() => (product?.runtimes ?? []).map((runtime) => `${runtime.id}@${runtime.version}@${runtime.program}`).join(' '), [product?.runtimes]);
  const { facts, reload, apply, available, loaded } = useFacts(api, watch);
  const location = useLocation();
  const requested: unknown = location.state;
  const requestedBackend = typeof requested === 'object' && requested !== null && 'backend' in requested && typeof requested.backend === 'string' ? requested.backend : null;
  const [selected, setSelected] = useState<string | null>(null);
  /** The write of the offers setting is open: the card says it is looking, whatever the facts still say. */
  const [writingOffers, setWritingOffers] = useState(false);
  /** How many checks of the release feeds the window is waiting for. */
  const [pendingChecks, setPendingChecks] = useState(0);
  const [planning, setPlanning] = useState<PlanRequest | null>(null);
  const [removing, setRemoving] = useState<Build | null>(null);
  /** EN5: the models of `from` move onto `to`, the build whose card asked; the dialog confirms first. */
  const [moving, setMoving] = useState<{ readonly from: Build; readonly to: Build } | null>(null);
  const [adopting, setAdopting] = useState<{ readonly backend: string | null } | null>(null);

  const overview = useMemo(() => (product === null ? null : overviewOf({ product, dashboard, facts })), [product, dashboard, facts]);
  const rows = useMemo(() => overview?.families.flatMap((family) => family.rows) ?? [], [overview]);
  // What the rows of the running configuration are called: a refusal of the product service names them
  // by their key, and the window answers with the name it knows.
  const modelNames = useMemo(() => displayNames(dashboard), [dashboard]);
  const builds = useMemo(() => rows.filter((row): row is Build => row.kind === 'build' && !row.incompatibleGpu), [rows]);
  const shown = useMemo(() => rows.find((row) => row.key === selected) ?? rows.find((row) => (row.kind === 'build' ? row.runtime.backend : row.backend) === requestedBackend) ?? (overview === null ? null : firstToShow(overview)), [rows, selected, requestedBackend, overview]);
  const nameOf = useCallback((id: Row['family']) => familyName(i18n, id), [i18n]);

  // What the Versions card says of the switch: the engines it applies to and what the feeds found,
  // from the same facts the rows are drawn from, and what the checks of the feeds came to (when the
  // last one ended, when the next may start, what the last one refused with). Whether the engine of
  // the panel has a source of newer versions at all decides what the card may claim: only an engine
  // the feeds cover can have been looked up for.
  const offers = useMemo<OffersState>(() => {
    if (overview === null) return { state: 'off' };
    const { applies, found } = offersOf(overview);
    const feed = facts?.feed ?? null;
    return offersState({
      enabled: overview.offersEnabled,
      // A check is only looked at while the switch is on: with the offers off the product asks the
      // feeds nothing, and the card must not say that it is looking.
      checking: writingOffers || (pendingChecks > 0 && overview.offersEnabled) || feed?.checking === true,
      applies,
      offers: found,
      checkedAtMs: feed?.checked_ms ?? null,
      retryAtMs: feed?.retry_at_ms ?? null,
      refused: feed?.refused ?? null,
      source: shown?.newerSource ?? false,
    });
  }, [overview, facts, writingOffers, pendingChecks, shown]);

  const engines = api.engines;

  /**
   * Asks the shell for a check of the release feeds now and takes the facts it answers with. The shell
   * waits for the check; the window does not: it says it is looking and draws what comes back. Requests
   * that overlap are the product's to fold into one check.
   */
  const checkNow = useCallback((): void => {
    if (engines === undefined || !available) return;
    setPendingChecks((count) => count + 1);
    void engines
      .checkNow()
      .then((found) => {
        apply(found);
      })
      .catch(() => undefined)
      .finally(() => {
        setPendingChecks((count) => count - 1);
      });
  }, [engines, available, apply]);

  // A check is asked for when the screen opens and whenever the registered runtimes change (an install,
  // an update or a removal ended): what upstream offers is read against what is installed now.
  const askedFor = useRef<string | null>(null);
  useEffect(() => {
    if (askedFor.current === watch) return;
    askedFor.current = watch;
    checkNow();
  }, [watch, checkNow]);

  /** Every click on an engine asks for a check in the background, as the person asked. */
  const select = useCallback(
    (key: string): void => {
      setSelected(key);
      checkNow();
    },
    [checkNow],
  );

  const jobOf = useCallback(
    (key: string): JobSnapshot | null => {
      const own = control.jobOf(key);
      if (own !== null) return own;
      // An install started before the page was opened again: told by what the job says of itself.
      const row = rows.find((candidate) => candidate.key === key);
      if (row?.kind !== 'missing') return null;
      return runningInstall(product?.jobs ?? [], [nameOf(row.family)]);
    },
    [control, rows, product?.jobs, nameOf],
  );

  const focusRow = useCallback((key: string) => {
    return (event: Event): void => {
      event.preventDefault();
      document.querySelector<HTMLElement>(`[data-row="${CSS.escape(key)}"] button`)?.focus();
    };
  }, []);

  const targets = useMemo<readonly AdoptTarget[]>(
    () => product === null ? [] : adoptableBackends(product),
    [product],
  );

  const ask = useCallback(
    (request: PlanRequest) => {
      setSelected(request.rowKey);
      setPlanning(request);
      // The button of a row is a click on that engine, too.
      checkNow();
    },
    [checkNow],
  );

  /** Asks for the build that would use the graphics card, in place of the one that runs on the processor; `offer` names another build the person chose (the optional one). */
  const startSwitch = useCallback(
    (build: Build, offer: BuildSwitch | null = build.compute?.switch ?? null): void => {
      if (offer === null) return;
      if (offer.kept) {
        // The build is the revision the registration kept: going to it is the roll back, which needs no dialog and is undone by one.
        void control.restore(build.runtime.id, nameOf(build.family), build.previous ?? '');
        return;
      }
      ask(requestOf('switch', build, nameOf(build.family), offer));
    },
    [ask, control, nameOf],
  );

  const onPrimary = useCallback(
    (kind: PrimaryKind, row: Row): void => {
      if (kind === 'cancel') {
        const job = jobOf(row.key);
        if (job !== null) control.cancel(job.id);
      } else if (kind === 'setUp') {
        select(row.key);
      } else if (kind === 'adopt' && row.kind === 'missing') {
        setAdopting({ backend: row.backend });
      } else if (kind === 'install' && row.kind === 'missing') {
        ask(requestOf('install', row, nameOf(row.family)));
      } else if (kind === 'update' && row.kind === 'build' && row.update !== null) {
        ask(requestOf('update', row, nameOf(row.family)));
      } else if (kind === 'switch' && row.kind === 'build') {
        startSwitch(row);
      } else if (kind === 'repair' && row.kind === 'build') {
        if (repairByReinstall(row)) ask(requestOf('repair', row, nameOf(row.family)));
        else setSelected(row.key);
      }
    },
    [ask, control, jobOf, nameOf, select, startSwitch],
  );

  const confirm = useCallback(
    (plan: InstallPlan, request: PlanRequest): void => {
      setPlanning(null);
      void control.install(plan, request.rowKey, request.engine, request.runtime);
    },
    [control],
  );

  // The switch writes the setting only where something can be offered: a product with no source of
  // newer versions holds it back with its reason (the facts say so), and so does one with no facts.
  // Turning it on asks the product for a check at once, which this waits for and takes the answer of;
  // turning it off changes no fact, so the facts are only read again.
  const onOffers = useMemo<((enabled: boolean) => void) | null>(() => {
    if (!available || engines === undefined || overview?.offersAvailable !== true) return null;
    return (enabled: boolean): void => {
      setWritingOffers(true);
      void (async (): Promise<void> => {
        try {
          await engines.setOffers(enabled);
          if (enabled) apply(await engines.checkNow());
          else await reload();
        } catch {
          // A refusal of the setting leaves the card as it stands: the switch keeps the state the
          // product has, and the next read says what the feeds found.
        } finally {
          setWritingOffers(false);
        }
      })();
    };
  }, [available, engines, overview?.offersAvailable, apply, reload]);

  const header = overview === null || !loaded ? null : <EnginesHead overview={overview} onAdopt={() => { setAdopting({ backend: null }); }} />;
  const shownJob = shown === null ? null : jobOf(shown.key);

  return (
    <div className="ib-page-frame pt-(--ib-content-pad-top) pb-12">
      {header ?? (
        <div className="mb-6">
          <h1 className="m-0 text-xl font-semibold">{t('engines.title')}</h1>
        </div>
      )}
      {overview?.configurationUnreadable === true && loaded ? (
        <Note className="mb-4" lead={t('engines.configUnreadable.lead')}>
          {t('engines.configUnreadable.body')}
        </Note>
      ) : null}
      {overview === null || !loaded || overview.families.length === 0 ? null : (
        <FamilyStrip
          overview={overview}
          selected={shown?.key ?? null}
          onSelect={(key) => {
            select(key);
            document.querySelector(`[data-row="${CSS.escape(key)}"]`)?.scrollIntoView({ block: 'nearest' });
          }}
        />
      )}
      {product === null || overview === null || !loaded ? (
        (connection === 'gone' || connection === 'lost') && product === null ? (
          <EmptyState icon={Cpu} title={t('engines.title')} description={t('engines.waiting')} />
        ) : (
          <div aria-busy="true">
            <span className="sr-only">{t('engines.loading')}</span>
            <Skeletons />
          </div>
        )
      ) : overview.families.length === 0 ? (
        <EmptyState icon={Cpu} title={t('engines.none.title')} description={t('engines.none.body')} />
      ) : (
        <div className={LAYOUT}>
          <BuildTable
            overview={overview}
            selected={shown?.key ?? null}
            jobOf={jobOf}
            onSelect={select}
            onPrimary={onPrimary}
            onRollback={(build) => {
              void control.rollback(build, nameOf(build.family));
            }}
            onReinstall={(build) => {
              ask(requestOf('install', build, nameOf(build.family)));
            }}
            onCopyPath={(build) => {
              void copyText(build.runtime.program).catch(() => undefined);
            }}
            onRemove={setRemoving}
          />
          <SidePanel
            row={shown}
            overview={overview}
            product={product}
            family={shown === null ? '' : nameOf(shown.family)}
            engine={shown === null ? '' : nameOf(shown.family)}
            job={shownJob}
            onOffers={onOffers}
            onCheckNow={engines !== undefined && available ? checkNow : null}
            offersState={offers}
            engineName={nameOf}
            onRepair={(build) => {
              ask(requestOf('repair', build, nameOf(build.family)));
            }}
            onSwitch={startSwitch}
            onCheckAgain={() => {
              // The snapshot reads the catalog and the overlay again first (a file edited by hand), then the facts.
              void api.dispatch({ action: 'refresh' }).catch(() => undefined);
              void reload();
            }}
            onCancel={(job) => {
              control.cancel(job.id);
            }}
            onInstall={(row: Missing) => {
              ask(requestOf('install', row, nameOf(row.family)));
            }}
            onAdopt={(row: Missing) => {
              setAdopting({ backend: row.backend });
            }}
            onRemove={setRemoving}
            onMove={(from, to) => {
              setSelected(to.key);
              setMoving({ from, to });
            }}
          />
        </div>
      )}
      {planning === null ? null : (
        <PlanDialog
          request={planning}
          find={control.findPlan}
          onConfirm={confirm}
          onAdopt={(backend) => {
            setPlanning(null);
            setAdopting({ backend });
          }}
          onClose={() => {
            setPlanning(null);
          }}
          onCloseAutoFocus={focusRow(planning.rowKey)}
        />
      )}
      {removing === null ? null : (
        <RemoveDialog
          build={removing}
          family={nameOf(removing.family)}
          modelNames={modelNames}
          onRemove={control.remove}
          moveTo={moveTarget(removing, builds)}
          onMove={(to, target) => control.moveModels(removing, to, target)}
          onClose={() => {
            setRemoving(null);
          }}
          onCloseAutoFocus={focusRow(removing.key)}
        />
      )}
      {moving === null ? null : (
        <MoveDialog
          from={moving.from}
          to={moving.to}
          family={nameOf(moving.to.family)}
          modelNames={modelNames}
          onMove={control.moveModels}
          onClose={() => {
            setMoving(null);
          }}
          onCloseAutoFocus={focusRow(moving.to.key)}
        />
      )}
      {adopting === null || targets.length === 0 || (adopting.backend !== null && !targets.some((entry) => entry.backend === adopting.backend)) ? null : (
        <AdoptDialog
          targets={targets}
          backend={adopting.backend}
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
    </div>
  );
}
