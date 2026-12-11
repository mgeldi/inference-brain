// The Roles screen (roles.html): the names apps send as `model`, the model and mode each names, what
// a request to each costs (read from the routing view, never a constant), how many it got today
// when the daemon counts them, an editor under the table, and on the right a copyable example
// request and the switch rules. A role is set or cleared with the product service's two actions; it
// lives in the user's own catalog and the shared one is never written. Nothing here edits a file.
import { Network } from 'lucide-react';
import { useCallback, useMemo, useState } from 'react';
import type { ReactNode } from 'react';

import { useAppState, useDashboard, useLive, useStore } from '../../app/AppContext';
import { EmptyState } from '../../components/ui/EmptyState';
import { Skeleton } from '../../components/ui/Skeleton';
import { copyText } from '../../lib/copyText';
import { useI18n } from '../../i18n/react';
import { buildItems, type ModelItem } from '../models/items';
import { useServedModels } from '../models/useServedModels';
import { DEFAULTS, flag, KEYS, whole } from '../settings/model';
import { routingOf } from '../settings/apiExamples';
import { useGateway } from '../home/useHomeData';
import { addressOf } from '../home/homeData';
import { ClearDialog } from './ClearDialog';
import { EDITOR_ID, LAYOUT, MODEL_FIELD, RAIL } from './layout';
import { EMPTY_DRAFT, SUGGESTED_NAMES, lastStartSeconds, rolesOf, viewOf, type Context, type Draft, type RoleEntry } from './model';
import { RoleEditor } from './RoleEditor';
import { RoleTable } from './RoleTable';
import { RolesHead } from './RolesHead';
import { RulesCard, type Rules } from './RulesCard';
import { UseCard } from './UseCard';
import { useRoleActions } from './useRoleActions';
import { useUsage } from './useUsage';

/** What the person is doing: writing a new role, or looking at one by its name; `null` is the first. */
type Target = { readonly kind: 'new' } | { readonly kind: 'role'; readonly name: string } | null;

function Page({ children, busy = false }: { readonly children: ReactNode; readonly busy?: boolean }) {
  return (
    <div aria-busy={busy ? true : undefined} className="ib-page-frame pt-(--ib-content-pad-top) pb-12">
      {children}
    </div>
  );
}

function Skeletons() {
  return (
    <div aria-hidden="true" className={LAYOUT}>
      <div className="grid gap-px overflow-hidden rounded-xl border border-line bg-surface p-4">
        {[0, 1, 2, 3, 4].map((index) => (
          <Skeleton key={index} className="my-2 h-8 w-full" />
        ))}
      </div>
      <Skeleton className="h-[260px] w-full rounded-xl" />
    </div>
  );
}

/** The limits of the routed switch as the catalog states them, or the defaults it falls back to. */
function rulesOf(settings: Readonly<Record<string, unknown>>): Rules {
  return {
    dwellSeconds: whole(settings, KEYS.dwell) ?? DEFAULTS.dwellSecs,
    perMinute: whole(settings, KEYS.perMinute) ?? DEFAULTS.perMinute,
    saveMemory: flag(settings, KEYS.promptCache) ?? DEFAULTS.promptCache,
  };
}

export function RolesScreen() {
  const { t } = useI18n();
  const store = useStore();
  const dashboard = useDashboard('status', 'models', 'runtime');
  const served = useServedModels();
  const product = useAppState((state) => state.product);
  const connection = useAppState((state) => state.connection);
  const expert = useAppState((state) => state.prefs?.mode === 'expert');
  const gateway = useGateway();
  const actions = useRoleActions();
  const usage = useUsage(dashboard !== null);
  const [target, setTarget] = useState<Target>(null);
  const [clearing, setClearing] = useState<string | null>(null);

  const live = useLive();
  const items = useMemo<ReadonlyMap<string, ModelItem>>(
    () => new Map((served === null ? [] : buildItems({ dashboard: served, product, live })).map((item) => [item.key, item])),
    [served, product, live],
  );
  const roles = useMemo<readonly RoleEntry[]>(() => (dashboard === null ? [] : rolesOf(dashboard)), [dashboard]);
  const activeRouting = dashboard?.status.gateway_routing ?? 'unknown';
  const routing = activeRouting === 'unknown' ? routingOf(product?.catalog.settings ?? {}) : activeRouting;
  const listening = gateway?.listening !== false;
  const context = useMemo<Context | null>(
    () => (dashboard === null ? null : { dashboard, items, live, routing, listening }),
    [dashboard, items, live, routing, listening],
  );
  const views = useMemo(() => (context === null ? [] : roles.map((role) => viewOf(role, context))), [context, roles]);

  const isNew = target?.kind === 'new';
  const chosen = target?.kind === 'role' ? roles.find((role) => role.name === target.name) : undefined;
  const selected: RoleEntry | null = isNew ? null : (chosen ?? roles[0] ?? null);
  const selectedView = selected === null ? null : (views.find((view) => view.role.name === selected.name) ?? null);
  const rows = dashboard?.models.models ?? [];
  const down = dashboard === null || connection === 'gone' || connection === 'lost';

  const focusEditorModel = useCallback((): void => {
    requestAnimationFrame(() => {
      document.getElementById(EDITOR_ID)?.scrollIntoView({ block: 'nearest' });
      document.querySelector<HTMLElement>(MODEL_FIELD)?.focus();
    });
  }, []);
  const copyName = useCallback(
    (name: string): void => {
      void copyText(name).then(
        () => {
          store.dispatch({ kind: 'toast', toast: { kind: 'neutral', title: 'roles.row.nameCopied' } });
        },
        () => undefined,
      );
    },
    [store],
  );
  const saved = useCallback(
    (draft: Draft): void => {
      setTarget({ kind: 'role', name: draft.name });
      usage.reload();
    },
    [usage],
  );

  const ownPort = selectedView?.cost.kind === 'ownPort' ? selectedView.cost.port : null;
  const exampleRole = selected?.name ?? roles[0]?.name ?? SUGGESTED_NAMES[0];
  const exampleAddress = gateway === null ? null : addressOf(ownPort === null ? gateway : { ...gateway, port: ownPort });
  const header = (
    <RolesHead
      canAdd={rows.length > 0}
      disabled={down}
      onAdd={() => {
        setTarget({ kind: 'new' });
        focusEditorModel();
      }}
    />
  );

  if (dashboard === null || context === null) {
    return (
      <Page busy={connection !== 'gone' && connection !== 'lost'}>
        {header}
        {connection === 'gone' || connection === 'lost' ? (
          <EmptyState icon={Network} title={t('roles.title')} description={t('roles.waiting')} />
        ) : (
          <>
            <span className="sr-only">{t('roles.loading')}</span>
            <Skeletons />
          </>
        )}
      </Page>
    );
  }

  const editor = isNew || selected !== null ? (
    <RoleEditor
      key={isNew ? 'new' : (selected?.name ?? 'none')}
      isNew={isNew}
      saved={selected === null ? EMPTY_DRAFT : { name: selected.name, model: selected.model, mode: selected.mode }}
      roles={roles}
      rows={rows}
      dwellSeconds={rulesOf(product?.catalog.settings ?? {}).dwellSeconds}
      startSeconds={lastStartSeconds(dashboard)}
      disabled={down}
      onSave={actions.save}
      onSaved={saved}
    />
  ) : null;

  return (
    <Page>
      {header}
      {roles.length === 0 && !isNew ? (
        <EmptyState icon={Network} title={t('roles.none.title')} description={t('roles.none.body')} />
      ) : (
        <div className={LAYOUT}>
          <div className="grid min-w-0 content-start gap-(--ib-gap)">
            {roles.length === 0 ? null : (
              <RoleTable
                views={views}
                selected={selected?.name ?? null}
                today={usage.value?.requests ?? null}
                disabled={down}
                onSelect={(name) => {
                  setTarget({ kind: 'role', name });
                }}
                onEdit={(name) => {
                  setTarget({ kind: 'role', name });
                  focusEditorModel();
                }}
                onCopyName={copyName}
                onClear={setClearing}
              />
            )}
            {editor}
          </div>
          <div className={RAIL}>
            <UseCard
              role={exampleRole}
              address={exampleAddress}
              keyNeeded={ownPort === null && gateway?.auth === 'token'}
              listening={ownPort !== null || gateway?.listening === true}
              ownPort={ownPort !== null}
            />
            <RulesCard rules={rulesOf(product?.catalog.settings ?? {})} expert={expert} usage={usage.value} known={usage.known} />
          </div>
        </div>
      )}
      {clearing === null ? null : (
        <ClearDialog
          name={clearing}
          onClear={actions.clear}
          onClose={() => {
            setClearing(null);
          }}
          onCloseAutoFocus={(event) => {
            event.preventDefault();
            document.querySelector<HTMLElement>('main button')?.focus();
          }}
        />
      )}
    </Page>
  );
}
