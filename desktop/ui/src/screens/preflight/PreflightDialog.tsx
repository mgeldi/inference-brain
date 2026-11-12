// The memory preflight modal (mockup `home-preflight`): a protected decision, so a modal. It says
// what the check measured as a memory rail with the red shortfall, offers three ways out, each one
// checked before it is offered, and keeps "Start anyway" apart as a danger button that asks a
// second time. Focus is trapped while it is open (Radix) and returns to what asked for the start.
import { TriangleAlert } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';

import { useApi, useAppState, useStore } from '../../app/AppContext';
import { MemoryRail, type RailSegment } from '../../components/domain/MemoryRail';
import { LockedOption, OptionCard, OptionGroup } from '../../components/domain/OptionCard';
import { StateGlyph } from '../../components/state/StateGlyph';
import { Button } from '../../components/ui/Button';
import { Dialog, DialogBody, DialogContent, DialogFooter } from '../../components/ui/Dialog';
import { Icon } from '../../components/ui/Icon';
import { Note } from '../../components/ui/Note';
import { Skeleton } from '../../components/ui/Skeleton';
import { useI18n } from '../../i18n/react';
import type { I18n } from '../../i18n';
import { SPACE } from '../../lib/symbols';
import { kText } from '../model-detail/words';
import type { PreflightFacts } from '../../api/preflight';
import { failureOf, runAction, type Session, type StartRequest, type StartResult } from './startFlow';
import { partsOf, situationOf, type SituationPart } from './situation';
import { useWays } from './useWays';
import { bodyOf, titleOf, whyWords } from './words';
import { firstOpen, WAY_ORDER, type WayName, type Ways } from './ways';
import { MIB_PER_GIB, gbFromMib } from '../../lib/size';


interface Ui {
  /** The refusal this state is about; a new measuring starts afresh. */
  readonly forId: number;
  readonly step: 'choose' | 'confirm';
  /** The way the person picked; `null` leaves the first one that can be taken chosen. */
  readonly choice: WayName | null;
  readonly busy: 'saving' | 'starting' | null;
  readonly error: string | null;
}

const fresh = (forId: number): Ui => ({ forId, step: 'choose', choice: null, busy: null, error: null });

const KIND: Readonly<Record<SituationPart, RailSegment['kind']>> = { other: 'other', weights: 'weights', rest: 'cache', over: 'over' };

/** The measured situation as a rail on the card, with what has no room in red. */
function Situation({ facts, name }: { readonly facts: PreflightFacts; readonly name: string }) {
  const i18n = useI18n();
  const { t, format } = i18n;
  const situation = situationOf(facts);
  if (situation.cardMib === null) return <Note>{t('preflight.rail.unknown')}</Note>;
  const label: Readonly<Record<SituationPart, string>> = {
    other: t('preflight.rail.other'),
    weights: name,
    rest: t('preflight.rail.rest'),
    over: t('preflight.rail.over'),
  };
  const parts = partsOf(situation);
  const segments: readonly RailSegment[] = parts.map((part) => ({
    kind: KIND[part.part],
    amount: part.drawnMib / MIB_PER_GIB,
    label: label[part.part],
    valueText: format.number(part.mib / MIB_PER_GIB, 1),
  }));
  const short = situation.shortMib;
  const need = situation.needMib === null ? '' : gbFromMib(i18n, situation.needMib);
  const summary =
    short === null
      ? t('preflight.rail.summaryFits', { other: gbFromMib(i18n, situation.otherMib ?? 0), model: name, need })
      : t('preflight.rail.summary', { other: gbFromMib(i18n, situation.otherMib ?? 0), model: name, need, over: gbFromMib(i18n, short) });
  return (
    <MemoryRail
      pool={t('preflight.rail.pool', { size: gbFromMib(i18n, situation.cardMib) })}
      headline={
        short === null ? undefined : (
          <>
            <b className="font-medium text-bad-fg tabular-nums">{gbFromMib(i18n, short)}</b>
            {SPACE}
            {t('preflight.rail.short')}
          </>
        )
      }
      capacity={situation.cardMib / MIB_PER_GIB}
      segments={segments}
      summary={summary}
      columns={2}
    />
  );
}

function Checking() {
  const { t } = useI18n();
  return (
    <div role="status" aria-busy="true" className="grid gap-2">
      <span className="sr-only">{t('preflight.ways.checking')}</span>
      {WAY_ORDER.map((way) => (
        <Skeleton key={way} className="h-[58px] w-full rounded-lg" />
      ))}
    </div>
  );
}

interface WaysProps {
  readonly ways: Ways;
  readonly name: string;
  readonly chosen: WayName | null;
  readonly disabled: boolean;
  readonly onChoose: (way: WayName) => void;
}

/** The three ways, in their order: each is a card that can be chosen, or the same card with its reason. */
function WayCards({ ways, name, chosen, disabled, onChoose }: WaysProps) {
  const i18n = useI18n();
  const { t, format } = i18n;
  const { less, system, hook } = ways;
  return (
    <OptionGroup
      label={t('preflight.ways.label')}
      value={chosen ?? ''}
      disabled={disabled}
      onValueChange={(next) => {
        const way = WAY_ORDER.find((candidate) => candidate === next);
        if (way !== undefined) onChoose(way);
      }}
    >
      {less.state === 'open' ? (
        <OptionCard
          value="less"
          title={t('preflight.ways.less.title', { context: kText(i18n, less.tokens), current: kText(i18n, less.current) })}
          aside={
            <>
              <StateGlyph name="ready" size={12} />
              {less.spareMib === null ? null : t('preflight.ways.less.aside', { free: gbFromMib(i18n, less.spareMib) })}
            </>
          }
          description={t('preflight.ways.less.body', { model: name })}
        />
      ) : (
        <LockedOption value="less" title={t('preflight.ways.less.titleLocked')} why={whyWords(i18n, less.why, 'less')} />
      )}
      {system.state === 'open' ? (
        <OptionCard
          value="system"
          title={t('preflight.ways.system.title')}
          aside={
            <>
              <StateGlyph name="half" size={12} color="quiet" />
              {t('preflight.ways.system.aside')}
            </>
          }
          description={t('preflight.ways.system.body')}
        />
      ) : (
        <LockedOption value="system" title={t('preflight.ways.system.title')} why={whyWords(i18n, system.why, 'system')} />
      )}
      {hook.state === 'open' ? (
        <OptionCard
          value="hook"
          title={t('preflight.ways.hook.title', { apps: format.list(hook.names) })}
          aside={t('preflight.ways.hook.aside', { wait: format.duration(hook.waitMs) })}
          description={t('preflight.ways.hook.body')}
        />
      ) : (
        <LockedOption value="hook" title={t('preflight.ways.hook.titleLocked')} why={whyWords(i18n, hook.why, 'hook')} />
      )}
    </OptionGroup>
  );
}

function primaryLabel(i18n: I18n, ways: Ways | null, chosen: WayName | null): string {
  const { t } = i18n;
  if (ways === null || chosen === null) return t('preflight.footer.start');
  if (chosen === 'less' && ways.less.state === 'open') return t('preflight.footer.startLess', { context: kText(i18n, ways.less.tokens) });
  return t(chosen === 'system' ? 'preflight.footer.startSystem' : 'preflight.footer.startHook');
}

interface PreflightDialogProps {
  readonly open: boolean;
  readonly session: Session;
  /** The person leaves it: nothing is started and nothing is saved. */
  readonly onCancel: () => void;
  /** Starts again (after a way's edit, or with the override) and says how it ended. */
  readonly attempt: (request: StartRequest) => Promise<StartResult>;
}

/** The dialog. It owns the person's picks and what is in flight; the provider owns the refusal. */
export function PreflightDialog({ open, session, onCancel, attempt }: PreflightDialogProps) {
  const i18n = useI18n();
  const { t, format } = i18n;
  const api = useApi();
  const store = useStore();
  const dashboard = useAppState((state) => state.dashboard);
  const [stored, setStored] = useState<Ui>(() => fresh(session.id));
  const backRef = useRef<HTMLButtonElement>(null);
  const ways = useWays(session);
  const ui = stored.forId === session.id ? stored : fresh(session.id);
  const { id } = session;
  const request = session.request;
  const patch = (change: Partial<Ui>): void => {
    setStored((before) => ({ ...(before.forId === id ? before : fresh(id)), ...change, forId: id }));
  };

  const row = dashboard?.models.models.find((candidate) => candidate.key === request.model);
  const name = row === undefined || row.display_name === '' ? request.model : row.display_name;
  const running = dashboard?.status.state === 'running' && dashboard.status.model !== null;
  const chosen: WayName | null = ways === null ? null : ui.choice !== null && ways[ui.choice].state === 'open' ? ui.choice : firstOpen(ways);
  const busy = ui.busy !== null;
  const facts = session.block.facts;

  useEffect(() => {
    if (ui.step === 'confirm') backRef.current?.focus();
  }, [ui.step]);

  const go = async (way: WayName | 'anyway'): Promise<void> => {
    patch({ busy: way === 'less' || way === 'system' ? 'saving' : 'starting', error: null });
    const picked = way === 'less' || way === 'system' ? ways?.[way] : undefined;
    if (picked !== undefined) {
      if (picked.state !== 'open') return;
      const saved = await runAction(api, store, { action: 'edit_model', key: request.model, fields: picked.edit.fields });
      const words = failureOf(saved);
      if (words !== null) {
        patch({ busy: null, error: words === '' ? t('preflight.error.saveNone') : t('preflight.error.save', { words }) });
        return;
      }
      patch({ busy: 'starting' });
    }
    const result = await attempt({ ...request, override: way === 'anyway' });
    if (result.kind === 'refused') {
      patch({
        busy: null,
        step: 'choose',
        error: result.words === '' ? t('preflight.error.startNone') : t('preflight.error.start', { words: result.words }),
      });
    }
  };

  const confirming = ui.step === 'confirm';
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next && !busy) onCancel();
      }}
    >
      <DialogContent
        title={confirming ? t('preflight.title.anyway', { model: name }) : titleOf(i18n, facts, name)}
        description={
          confirming
            ? t('preflight.body.anyway', { model: name })
            : `${bodyOf(i18n, facts, name)}${running ? `${SPACE}${t('preflight.body.kept')}` : ''}`
        }
        icon={<Icon icon={TriangleAlert} size={20} className="text-warn" />}
        className="[@media(max-height:640px)]:top-4 [@media(max-height:640px)]:max-h-[calc(100vh-32px)]"
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          const back = session.opener;
          (back?.isConnected === true ? back : document.getElementById('main'))?.focus();
        }}
      >
        {confirming ? (
          <div aria-hidden="true" className="h-4" />
        ) : (
          <DialogBody>
            <Situation facts={facts} name={name} />
            {ways === null ? (
              <Checking />
            ) : (
              <WayCards
                ways={ways}
                name={name}
                chosen={chosen}
                disabled={busy}
                onChoose={(way) => {
                  patch({ choice: way });
                }}
              />
            )}
            <span role="status" className="sr-only">
              {ui.busy === null ? null : t(ui.busy === 'saving' ? 'preflight.busy.saving' : 'preflight.busy.starting')}
            </span>
            {ui.error === null ? null : (
              <p role="alert" className="m-0 flex items-start gap-2 text-bad-fg">
                <StateGlyph name="failed" className="mt-0.5" />
                <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">{ui.error}</span>
              </p>
            )}
          </DialogBody>
        )}
        <DialogFooter
          className="sticky bottom-0 flex-wrap bg-panel"
          summary={t('preflight.footer.measured', { time: format.clock(session.measuredAt) })}
        >
          {confirming ? (
            <>
              <Button
                ref={backRef}
                variant="ghost"
                disabled={busy}
                onClick={() => {
                  patch({ step: 'choose' });
                }}
              >
                {t('preflight.footer.back')}
              </Button>
              <Button
                variant="danger"
                busy={busy}
                aria-disabled={busy ? true : undefined}
                onClick={() => {
                  if (!busy) void go('anyway');
                }}
              >
                {t('preflight.footer.confirmAnyway')}
              </Button>
            </>
          ) : (
            <>
              <Button variant="ghost" disabled={busy} onClick={onCancel}>
                {t('preflight.footer.cancel')}
              </Button>
              {/* A native hint, not a tooltip: a tooltip on a focused button would take the first Esc that is meant for the dialog. */}
              <Button
                variant="danger"
                disabled={busy}
                title={t('preflight.footer.anywayHint')}
                onClick={() => {
                  patch({ step: 'confirm', error: null });
                }}
              >
                {t('preflight.footer.anyway')}
              </Button>
              <Button
                variant="primary"
                busy={busy}
                disabled={chosen === null}
                aria-disabled={busy ? true : undefined}
                onClick={() => {
                  if (!busy && chosen !== null) void go(chosen);
                }}
              >
                {primaryLabel(i18n, ways, chosen)}
              </Button>
            </>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
