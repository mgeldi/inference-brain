// The one action of a row, drawn the same in a card and in the list: a status pill where the model
// is in a state, a small button where there is something to press, nothing where there is nothing.
import { useState } from 'react';
import { useNavigate } from 'react-router';

import type { ModelDraft } from '../../api';
import { useApi, useAppState, useStore } from '../../app/AppContext';
import type { AppStore as Store, AppState } from '../../app/store';
import { ENGINES, WIZARD } from '../../app/routes';
import { Button } from '../../components/ui/Button';
import { StatusPill } from '../../components/state/StatusPill';
import { useI18n } from '../../i18n/react';
import type { MessageKey } from '../../i18n';
import { cardFaultOf, faultWaysIn, llamaRuntimeOf, pairForEngine, type CardFault, type FaultWay } from './fault';
import { finishDraft, finishFailureOf } from './finishSetup';
import type { ModelItem } from './items';
import { useRunAction } from './jobs';
import { engineOf, type RowAction } from './words';

interface RowActionViewProps {
  readonly item: ModelItem;
  readonly action: RowAction;
  /** A load of this row has been sent and has not ended. */
  readonly busy: boolean;
  readonly onLoad: (item: ModelItem) => void;
  readonly onSetUp: (item: ModelItem) => void;
  /** Opens the removal of the card: one way out of a fault. */
  readonly onRemove?: (item: ModelItem) => void;
}

const LOAD_LABEL = { load: 'models.action.load', switch: 'models.action.switch', retry: 'models.action.retry' } as const;

export function RowActionView({ item, action, busy, onLoad, onSetUp, onRemove }: RowActionViewProps) {
  const i18n = useI18n();
  const { t, dynamic } = i18n;
  switch (action.kind) {
    case 'state':
      return <StatusPill state={action.glyph} label={dynamic(action.label)} progress={action.progress} />;
    case 'set-up':
      return (
        <Button
          size="sm"
          aria-label={t('models.action.named', { action: t('models.action.setUp', { engine: engineOf(item, i18n) }), model: item.name })}
          onClick={() => {
            onSetUp(item);
          }}
        >
          {t('models.action.setUp', { engine: engineOf(item, i18n) })}
        </Button>
      );
    case 'load': {
      const label = dynamic(LOAD_LABEL[action.label]);
      return (
        <Button
          size="sm"
          disabled={action.blocked}
          busy={busy}
          aria-label={t('models.action.named', { action: label, model: item.name })}
          onClick={() => {
            onLoad(item);
          }}
        >
          {label}
        </Button>
      );
    }
    case 'finish':
      return <FinishSetup modelKey={item.key} name={item.name} />;
    case 'fault': {
      const fault = cardFaultOf(item.fit.fault ?? null, item.fit.faultDetail);
      if (fault === null) return null;
      return (
        <FaultActions
          modelKey={item.key}
          name={item.name}
          fault={fault}
          onRemove={
            onRemove === undefined
              ? undefined
              : () => {
                  onRemove(item);
                }
          }
        />
      );
    }
    case 'none':
      return null;
  }
}

/** The toast's description for each way a finish fails. */
const FAILURE_WORDS = {
  own_path: 'models.addSheet.strata.own_path',
  qwen4_gguf: 'models.addSheet.strata.qwen4_gguf',
  architecture: 'models.addSheet.strata.architecture',
  taken: 'models.finish.taken',
  words: 'models.finish.failedWords',
  logs: 'models.finish.failedWhy',
} as const satisfies Record<string, MessageKey>;

/** "Finish setup" of a Strata card without its pack: the add again, which prepares the pack. */
function FinishSetup({ modelKey, name }: { readonly modelKey: string; readonly name: string }) {
  const { t } = useI18n();
  const run = useRunAction();
  const store = useStore();
  const models = useAppState((state) => state.product?.catalog.models) ?? [];
  const row = models.find((model) => model.key === modelKey);
  const [busy, setBusy] = useState(false);
  const label = busy ? t('models.action.finishing') : t('models.action.finishSetup');
  const finish = async (): Promise<void> => {
    if (row === undefined || busy) return;
    setBusy(true);
    const outcome = await run({ action: 'register_model', draft: finishDraft(row) });
    setBusy(false);
    if (outcome.ok) {
      store.dispatch({ kind: 'toast', toast: { kind: 'good', title: 'models.finish.done', values: { model: name } } });
      return;
    }
    toastFailure(store, 'models.finish.failed', name, outcome, models);
  };
  return (
    <Button
      size="sm"
      busy={busy}
      disabled={row === undefined}
      aria-label={t('models.action.named', { action: t('models.action.finishSetup'), model: name })}
      onClick={() => {
        void finish();
      }}
    >
      {label}
    </Button>
  );
}

type CatalogRows = NonNullable<AppState['product']>['catalog']['models'];

/**
 * The toast of a refused add again (a finish, a move to llama.cpp, another folder): why, in the
 * window's words where it has them. It changed nothing, so it passes after the normal hold instead
 * of covering the page until it is closed.
 */
function toastFailure(
  store: Store,
  title: 'models.finish.failed' | 'models.fault.failed',
  model: string,
  outcome: { readonly result: unknown; readonly words: string },
  models: CatalogRows,
): void {
  const failure = finishFailureOf(outcome.result, outcome.words);
  const holder = failure.kind === 'taken' ? (models.find((row) => row.key === failure.holder)?.display_name ?? failure.holder) : '';
  store.dispatch({
    kind: 'toast',
    toast: {
      kind: 'bad',
      title,
      description: FAILURE_WORDS[failure.kind === 'strata' ? failure.reason : failure.kind],
      values: {
        model,
        architecture: failure.kind === 'strata' ? failure.architecture : '',
        holder,
        reason: failure.kind === 'words' ? failure.words : '',
      },
      passes: true,
      ...(failure.kind === 'logs' ? { action: 'openLogs' as const } : {}),
    },
  });
}

const WAY_LABEL = { finish: 'models.action.finishSetup', llama: 'models.fault.llama', folder: 'models.fault.folder', remove: 'models.fault.remove' } as const;

/** The engine a file Strata does not run is added to, by name: the label of the way that sets it up first. */
const LLAMA_NAME = 'llama.cpp';

interface FaultActionsProps {
  readonly modelKey: string;
  readonly name: string;
  readonly fault: CardFault;
  /** Opens the removal of the card; a place that cannot remove one leaves it out. */
  readonly onRemove?: (() => void) | undefined;
}

/**
 * The ways out of a card that cannot start as it is set up (`fault.ts`), the very ways its sentence
 * names (`faultWaysIn`): a Strata card without its pack is finished; a file Strata does not run is
 * added again under llama.cpp (the same key, so its history stays), or, where llama.cpp is not
 * installed, the Engines page sets it up first; a folder that lacks a file is given the released
 * model by the setup's one button or another folder; either card can be removed where the place
 * can remove one. Each add again is the add's own check (`register_model`), so a folder that still
 * lacks a file is refused with the reason.
 */
export function FaultActions({ modelKey, name, fault, onRemove }: FaultActionsProps) {
  const { t } = useI18n();
  const api = useApi();
  const run = useRunAction();
  const store = useStore();
  const navigate = useNavigate();
  const product = useAppState((state) => state.product);
  const [busy, setBusy] = useState<FaultWay | null>(null);
  const models = product?.catalog.models ?? [];
  const row = models.find((model) => model.key === modelKey);
  if (row === undefined) return null;
  const llama = llamaRuntimeOf(product);
  const pair = pairForEngine(product?.pairs.lists ?? [], row.backend);
  const ways = faultWaysIn(fault, product, row.backend, onRemove !== undefined);
  // The pack is finished by the card's own button, on Home and the model page as on the card.
  if (ways.includes('finish')) return <FinishSetup modelKey={modelKey} name={name} />;
  const again = async (way: FaultWay, draft: ModelDraft, done: 'models.fault.moved' | 'models.fault.folderSet'): Promise<void> => {
    setBusy(way);
    const outcome = await run({ action: 'register_model', draft });
    setBusy(null);
    if (outcome.ok) store.dispatch({ kind: 'toast', toast: { kind: 'good', title: done, values: { model: name } } });
    else toastFailure(store, 'models.fault.failed', name, outcome, models);
  };
  const press = async (way: FaultWay): Promise<void> => {
    if (way === 'remove') {
      onRemove?.();
      return;
    }
    if (way === 'pair') {
      if (pair !== null) void navigate(WIZARD.path, { state: { step: 'recommend', pair: pair.id } });
      return;
    }
    if (way === 'engine') {
      void navigate(ENGINES.path);
      return;
    }
    if (way === 'llama') {
      if (llama === null) return;
      await again(way, { ...finishDraft(row), backend: llama.backend, runtime_id: llama.id, fields: { ...row.fields, args: [] } }, 'models.fault.moved');
      return;
    }
    const folder = await api.pickPath('folder').catch(() => null);
    if (folder !== null) await again(way, { ...finishDraft(row), artifact: folder }, 'models.fault.folderSet');
  };
  return (
    <span className="inline-flex flex-wrap items-center justify-end gap-1">
      {ways.map((way) => {
        const label =
          way === 'pair'
            ? t('models.fault.pair', { model: pair?.label ?? '' })
            : way === 'engine'
              ? t('models.action.setUp', { engine: LLAMA_NAME })
              : t(WAY_LABEL[way]);
        return (
          <Button
            key={way}
            size="sm"
            variant={way === ways[0] ? 'secondary' : 'ghost'}
            busy={busy === way}
            disabled={busy !== null && busy !== way}
            aria-label={t('models.action.named', { action: label, model: name })}
            onClick={() => {
              void press(way);
            }}
          >
            {label}
          </Button>
        );
      })}
    </span>
  );
}
