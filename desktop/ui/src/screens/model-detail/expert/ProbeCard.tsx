// The context probe card: what the last measurement found and what it recommends, and the three
// things a person can ask for. Adopting the recommendation only moves the memory slider and waits
// for the bar's button; Estimate runs nothing; Start probe occupies the model and is only ever sent
// after an explicit "yes" in a dialog that says so. The state is the daemon's, read from the
// dashboard, so the card says what is, not what was asked.
import { Play, X } from 'lucide-react';
import { memo, useState } from 'react';

import type { ProbeProfile, ProbeEstimate, ProbeRun } from '../../../api/contextProbe';
import { OptionCard, OptionGroup } from '../../../components/domain/OptionCard';
import { StateGlyph } from '../../../components/state/StateGlyph';
import { Button } from '../../../components/ui/Button';
import { Card } from '../../../components/ui/Card';
import { Dialog, DialogBody, DialogContent, DialogFooter } from '../../../components/ui/Dialog';
import { Note } from '../../../components/ui/Note';
import { Progress } from '../../../components/ui/Progress';
import { useI18n } from '../../../i18n/react';
import type { I18n } from '../../../i18n';
import { MIDDLE_DOT, SPACE } from '../../../lib/symbols';
import { slotFactor } from '../apply';
import { kText } from '../words';
import { caseCounts, highestOk, perSlotOf, reachedOf, type ProbeView } from './probe';
import { useContextProbe } from './useContextProbe';
import type { ExpertView } from './view';

const PROFILES: readonly ProbeProfile[] = ['quick', 'deep'];

function isProfile(value: string): value is ProbeProfile {
  return PROFILES.some((profile) => profile === value);
}

function profileName(i18n: I18n, profile: ProbeProfile): string {
  return i18n.t(profile === 'quick' ? 'modelExpert.probe.profileQuick' : 'modelExpert.probe.profileDeep');
}

/** Tokens as the page says them: a "K" figure, whole thousands. */
function tokensText(i18n: I18n, tokens: number): string {
  return i18n.format.number(tokens);
}

function EstimateLine({ estimate }: { readonly estimate: ProbeEstimate }) {
  const i18n = useI18n();
  const { t, format } = i18n;
  const margin = estimate.safety_margin_mib > 0 ? ` ${MIDDLE_DOT} ${t('modelExpert.probe.estimateMargin', { size: format.bytes(estimate.safety_margin_mib * 1024 * 1024) })}` : '';
  const by = estimate.confidence === 'unknown' ? '' : t(`modelExpert.probe.estimateBy.${estimate.confidence}`);
  return (
    <p className="m-0 text-xs text-fg-2">
      <b className="font-medium text-fg">{t('modelExpert.probe.estimateTitle', { size: kText(i18n, estimate.estimated_context) })}</b>
      {by === '' ? null : (
        <>
          {SPACE}
          {MIDDLE_DOT}
          {SPACE}
          {by}
        </>
      )}
      {margin}
    </p>
  );
}

function Facts({ result, recommended }: { readonly result: ProbeRun; readonly recommended: number | null }) {
  const i18n = useI18n();
  const { t, format } = i18n;
  const counts = caseCounts(result);
  const best = highestOk(result);
  const rows: { readonly term: string; readonly value: string }[] = [
    { term: t('modelExpert.probe.tried'), value: i18n.tn('modelExpert.probe.triedValue', counts.total, { profile: profileName(i18n, result.profile === 'unknown' ? 'quick' : result.profile), ok: counts.ok }) },
  ];
  if (best !== null) {
    const tokens = tokensText(i18n, reachedOf(best));
    rows.push({
      term: t('modelExpert.probe.highest'),
      value: best.decode_tps === null ? t('modelExpert.probe.highestValue', { tokens }) : t('modelExpert.probe.highestSpeed', { tokens, speed: format.number(best.decode_tps, 1) }),
    });
  }
  if (recommended !== null) rows.push({ term: t('modelExpert.probe.margin'), value: t('modelExpert.probe.marginValue', { size: kText(i18n, recommended) }) });
  return (
    <dl className="m-0 mt-2.5 ml-6 grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-1 text-xs leading-[18px]">
      {rows.map((row) => (
        <div key={row.term} className="contents">
          <dt className="text-fg-3">{row.term}</dt>
          <dd className="m-0 tabular-nums">{row.value}</dd>
        </div>
      ))}
    </dl>
  );
}

function Headline({ view }: { readonly view: ProbeView }) {
  const i18n = useI18n();
  const { t } = i18n;
  switch (view.kind) {
    case 'idle':
      return (
        <div>
          <b className="font-medium">{t('modelExpert.probe.idleTitle')}</b>
          <p className="m-0 mt-1 max-w-[60ch] text-xs text-fg-3">{t('modelExpert.probe.idleBody')}</p>
        </div>
      );
    case 'estimating':
      return (
        <div className="flex items-center gap-2" role="status">
          <StateGlyph name="loading" />
          <b className="font-medium">{t('modelExpert.probe.estimating')}</b>
        </div>
      );
    case 'running': {
      const { active } = view;
      const total = Math.max(active.completed_cases, 1);
      return (
        <div className="grid gap-2" role="status">
          <div className="flex items-center gap-2">
            <StateGlyph name="loading" />
            <b className="font-medium">{i18n.tn('modelExpert.probe.running', active.completed_cases, { ok: active.ok_cases })}</b>
            {active.current_context === null ? null : <span className="text-xs text-fg-3">{t('modelExpert.probe.runningNow', { size: tokensText(i18n, active.current_context) })}</span>}
          </div>
          <Progress value={(active.ok_cases / total) * 100} label={t('modelExpert.probe.title')} className="ml-6" />
        </div>
      );
    }
    case 'cancelling':
      return (
        <div className="flex items-center gap-2" role="status">
          <StateGlyph name="loading" />
          <b className="font-medium">{t('modelExpert.probe.cancelling')}</b>
        </div>
      );
    case 'done':
      return (
        <div>
          <div className="flex flex-wrap items-center gap-x-2">
            <StateGlyph name={view.recommended === null ? 'stopped' : 'ready'} />
            <b className="font-medium">
              {view.recommended === null ? t('modelExpert.probe.recommendNone') : t('modelExpert.probe.recommend', { size: kText(i18n, view.recommended) })}
            </b>
          </div>
          <Facts result={view.result} recommended={view.recommended} />
        </div>
      );
    case 'failed':
      return (
        <div className="flex items-center gap-2" role="status">
          <StateGlyph name="failed" />
          <span>
            {view.end.kind === 'cancelled'
              ? t('modelExpert.probe.cancelled')
              : view.end.reason === ''
                ? t('modelExpert.probe.failedNone')
                : t('modelExpert.probe.failed', { reason: view.end.reason })}
          </span>
        </div>
      );
    case 'elsewhere':
      return <Note>{t('modelExpert.probe.elsewhere', { model: view.model })}</Note>;
  }
}

interface StartDialogProps {
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  readonly model: string;
  readonly onConfirm: (profile: ProbeProfile) => void;
}

/** The explicit yes: what the probe does to the model, how thorough it should be, and the way back. */
function StartDialog({ open, onOpenChange, model, onConfirm }: StartDialogProps) {
  const { t } = useI18n();
  const [profile, setProfile] = useState<ProbeProfile>('quick');
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent title={t('modelExpert.probe.dialog.title')} description={t('modelExpert.probe.dialog.body', { model })} closeLabel={t('modelExpert.probe.dialog.close')}>
        <DialogBody>
          <OptionGroup
            label={t('modelExpert.probe.dialog.profile')}
            value={profile}
            onValueChange={(next) => {
              if (isProfile(next)) setProfile(next);
            }}
          >
            <OptionCard value="quick" title={t('modelExpert.probe.dialog.quick')} description={<span className="text-fg-2">{t('modelExpert.probe.dialog.quickHint')}</span>} />
            <OptionCard value="deep" title={t('modelExpert.probe.dialog.deep')} description={<span className="text-fg-2">{t('modelExpert.probe.dialog.deepHint')}</span>} />
          </OptionGroup>
        </DialogBody>
        <DialogFooter>
          <Button
            variant="ghost"
            className="ml-auto"
            onClick={() => {
              onOpenChange(false);
            }}
          >
            {t('modelExpert.probe.dialog.cancel')}
          </Button>
          <Button
            variant="primary"
            icon={Play}
            onClick={() => {
              onConfirm(profile);
            }}
          >
            {t('modelExpert.probe.dialog.confirm')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

/**
 * The context probe's card. `staged` is the memory the slider is at: the line that says a recommended
 * size was taken over holds only while the memory still is that size, so the card is drawn for every
 * step of the slider and the rest of the Expert view is not.
 */
export const ProbeCard = memo(function ProbeCard({ view, staged }: { readonly view: ExpertView; readonly staged: number | null }) {
  const i18n = useI18n();
  const { t } = i18n;
  const { detail } = view;
  const key = detail.row.key;
  const probe = useContextProbe(key);
  const [confirming, setConfirming] = useState(false);
  const [adopted, setAdopted] = useState<number | null>(null);
  const supported = detail.row.engine_family === 'llama-cpp';
  const state = probe.view;
  const occupied = state.kind === 'estimating' || state.kind === 'running' || state.kind === 'cancelling' || state.kind === 'elsewhere';
  const idle = supported && !occupied && probe.asking === null;
  const recommended = state.kind === 'done' ? state.recommended : null;
  const stoppable = state.kind === 'estimating' || state.kind === 'running';
  const adopt = (): void => {
    if (recommended === null) return;
    const tokens = perSlotOf(recommended, slotFactor(detail.row));
    detail.stageContext(tokens);
    setAdopted(tokens);
  };
  return (
    <Card id="md-probe" aria-label={t('modelExpert.probe.label')}>
      <div className="grid items-start gap-4 p-4 @min-[560px]:grid-cols-[minmax(0,1fr)_auto]">
        <div className="grid min-w-0 gap-2.5">
          {supported ? <Headline view={state} /> : <Note>{t('modelExpert.probe.notSupported')}</Note>}
          {probe.estimate === null || !supported || state.kind === 'running' ? null : <EstimateLine estimate={probe.estimate} />}
        </div>
        <div className="flex flex-wrap items-center gap-1.5 @min-[560px]:grid @min-[560px]:justify-items-end">
          {recommended === null ? null : (
            <Button size="sm" variant="secondary" disabled={detail.apply.busy} onClick={adopt}>
              {t('modelExpert.probe.adopt')}
            </Button>
          )}
          <div className="flex items-center gap-1.5">
            {stoppable ? (
              <Button
                size="sm"
                variant="ghost"
                icon={X}
                busy={probe.asking === 'cancel'}
                disabled={probe.asking !== null}
                onClick={() => {
                  void probe.cancelNow();
                }}
              >
                {t('modelExpert.probe.cancel')}
              </Button>
            ) : (
              <>
                <Button
                  size="sm"
                  variant="ghost"
                  busy={probe.asking === 'estimate'}
                  disabled={!idle}
                  onClick={() => {
                    void probe.estimateNow();
                  }}
                >
                  {t('modelExpert.probe.estimate')}
                </Button>
                <Button
                  size="sm"
                  variant="ghost"
                  icon={Play}
                  busy={probe.asking === 'start'}
                  disabled={!idle}
                  onClick={() => {
                    setConfirming(true);
                  }}
                >
                  {t('modelExpert.probe.start')}
                </Button>
              </>
            )}
          </div>
        </div>
      </div>
      {adopted === null || recommended === null || staged !== adopted ? null : (
        <p role="status" className="m-0 px-4 pb-3 text-xs text-fg-2">
          {t('modelExpert.probe.adopted', { size: kText(i18n, adopted) })}
        </p>
      )}
      {probe.refused === null ? null : (
        <p role="alert" className="m-0 px-4 pb-3 text-xs text-bad-fg">
          {probe.refused === '' ? t('modelExpert.probe.refusedNone') : t('modelExpert.probe.refused', { words: probe.refused })}
        </p>
      )}
      <Note lead={t('modelExpert.probe.noteLead')} className="px-4 pb-4">
        {t('modelExpert.probe.note')}
      </Note>
      <StartDialog
        open={confirming}
        onOpenChange={setConfirming}
        model={detail.name}
        onConfirm={(profile) => {
          setConfirming(false);
          void probe.startNow(profile);
        }}
      />
    </Card>
  );
});
