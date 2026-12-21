// The "Versions" card: the one switch that decides whether newer, untested versions are offered.
// Off, the pinned and tested versions are all there is. The switch is the product's to keep
// (a flag in its state file); a window whose product has no source of newer versions, or cannot say,
// shows it held back, with the reason, and no offer ever appears.
//
// Turning the switch on asks the release feeds, and so does "Check now" and every click on an engine, so
// the card shows what came of it: that a check is running, the offer it found with its engine and
// version, that nothing newer is there with the time the feeds were read, that the last check did not
// answer, that this hour's share of checks is used up with the time the next one may start, or that the
// switch applies to no engine here — the feeds name newer builds only for the engines Inference Brain
// installed. The description beside the switch says the same in advance.
import type { ReactNode } from 'react';

import { StateGlyph } from '../../components/state/StateGlyph';
import { Icon } from '../../components/ui/Icon';
import { Info } from 'lucide-react';
import { Button } from '../../components/ui/Button';
import { Card, CardBody, CardHeader } from '../../components/ui/Card';
import { Note } from '../../components/ui/Note';
import { Switch } from '../../components/ui/Switch';
import { useI18n } from '../../i18n/react';
import { versionsNote, type OffersState, type OfferFound } from './offers';
import type { FamilyId, System } from './model';

interface VersionsCardProps {
  readonly system: System;
  /** The engine whose panel this card stands in; `null` when none is selected. */
  readonly family: FamilyId | null;
  readonly offers: boolean;
  /** What the checks of the release feeds came to. */
  readonly state: OffersState;
  /** The engine an offer belongs to, in the screen's words. */
  readonly engineName: (family: FamilyId) => string;
  /** `null`: nothing behind the switch. */
  readonly onOffers: ((enabled: boolean) => void) | null;
  /** Asks for a check right now; `null` when the shell has no such command. */
  readonly onCheckNow: (() => void) | null;
}

/** One line of the card's answer: an icon that carries the meaning, and the window's words. */
function Answer({ children, busy = false }: { readonly children: ReactNode; readonly busy?: boolean }) {
  return (
    <p className="m-0 flex gap-2 text-xs/[18px] text-fg-3" aria-busy={busy ? true : undefined}>
      {busy ? <StateGlyph name="loading" size={12} className="mt-0.5" /> : <Icon icon={Info} size={14} className="mt-0.5" />}
      <span role="status">{children}</span>
    </p>
  );
}

export function VersionsCard({ system, family, offers, state, engineName, onOffers, onCheckNow }: VersionsCardProps) {
  const i18n = useI18n();
  const { t, format } = i18n;
  const which = versionsNote(system, family);
  // The Windows sentence stands on Windows and the Linux one on Linux: a person is told about the
  // system they are on, not about the other one. Both are about vLLM's two routes, so they are told
  // in vLLM's own panel only.
  const note =
    which === 'windows'
      ? { lead: t('engines.versions.noteWindowsLead'), text: t('engines.versions.noteWindows') }
      : which === 'linux'
        ? { lead: t('engines.versions.noteLinuxLead'), text: t('engines.versions.noteLinux') }
        : null;
  const one = (offer: OfferFound): ReactNode => (
    <Answer key={offer.family}>{t('engines.versions.offersFound', { version: offer.version, engine: engineName(offer.family) })}</Answer>
  );
  const answer: ReactNode =
    state.state === 'checking' ? (
      <Answer busy>{t('engines.versions.offersChecking')}</Answer>
    ) : state.state === 'noEngines' ? (
      <Answer>{t('engines.versions.offersNoEngines')}</Answer>
    ) : state.state === 'found' ? (
      state.offers.map(one)
    ) : state.state === 'noSource' ? (
      // Nothing was looked up for this engine: the card must not say that nothing newer was found.
      <Answer>{t('engines.versions.noSource')}</Answer>
    ) : state.state === 'refused' ? (
      <>
        <Answer>{t('engines.versions.offersRefused')}</Answer>
        {/* What the feed itself said (a host, a status), under the window's own sentence. */}
        <p className="m-0 pl-6 text-xs/[18px] text-fg-3">{state.words}</p>
      </>
    ) : state.state === 'never' ? (
      <Answer>{t('engines.versions.offersNever')}</Answer>
    ) : state.state === 'none' ? (
      <>
        <Answer>{t('engines.versions.offersNone', { time: format.clock(state.checkedAtMs) })}</Answer>
        {state.retryAtMs === null ? null : <Answer>{t('engines.versions.offersRetry', { time: format.clock(state.retryAtMs) })}</Answer>}
      </>
    ) : null;
  // The product asks the feeds nothing while the switch is off, so the button stands only beside a switch that is on.
  const checkNow = onCheckNow === null || !offers ? null : (
    <div className="mt-3 flex flex-wrap items-center gap-2">
      <Button
        variant="secondary"
        size="sm"
        disabled={state.state === 'checking'}
        onClick={() => {
          onCheckNow();
        }}
      >
        {t('engines.versions.checkNow')}
      </Button>
    </div>
  );
  return (
    <Card aria-labelledby="versions-title">
      <CardHeader title={<span id="versions-title">{t('engines.versions.title')}</span>} level={2} />
      <CardBody>
        <div className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-6 gap-y-1">
          <span id="offers-label" className="font-medium">
            {t('engines.versions.offers')}
          </span>
          <span id="offers-hint" className="col-1 max-w-[72ch] text-xs/[18px] text-fg-3">
            {onOffers === null ? t('engines.versions.offersUnavailable') : t('engines.versions.offersHint')}
          </span>
          <span className="col-2 row-[1/3] flex items-center justify-end">
            <Switch
              ariaLabel={t('engines.versions.offersAria')}
              aria-describedby="offers-hint"
              checked={offers}
              disabled={onOffers === null}
              onCheckedChange={(next) => {
                onOffers?.(next);
              }}
            />
          </span>
        </div>
        {answer === null ? null : <div className="mt-3 grid gap-1" data-offers-state={state.state}>{answer}</div>}
        {checkNow}
        {note === null ? null : <Note className="mt-3" lead={note.lead}>{note.text}</Note>}
      </CardBody>
    </Card>
  );
}
