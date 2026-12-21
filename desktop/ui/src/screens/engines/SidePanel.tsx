// The column on the right: the engine that is selected (or the first that needs a hand) and the
// card with the version switch. Which card the engine gets depends on what is true of it: installed
// builds show what they are, an engine that is not installed shows how to set it up, and vLLM on
// Windows shows its guided steps.
import type { JobSnapshot, ProductSnapshot } from '../../api';
import type { BuildSwitch } from '../../api/engines';
import { Note } from '../../components/ui/Note';
import { useI18n } from '../../i18n/react';
import { hasTopPair, pairsOfEngine } from '../wizard/pairs';
import { BuildCard } from './BuildCard';
import { GuidedCard } from './GuidedCard';
import { MissingCard } from './MissingCard';
import type { Build, FamilyId, Missing, Overview, Row } from './model';
import { moveSources } from './moveModels';
import type { OffersState } from './offers';
import { isGuided } from './rowActions';
import { VersionsCard } from './VersionsCard';

interface SidePanelProps {
  readonly row: Row | null;
  readonly overview: Overview;
  readonly product: ProductSnapshot;
  readonly family: string;
  readonly engine: string;
  readonly job: JobSnapshot | null;
  readonly onOffers: ((enabled: boolean) => void) | null;
  /** Asks for a check of the release feeds right now; `null` when the shell has no such command. */
  readonly onCheckNow: (() => void) | null;
  /** What the switch's reading came to, for the Versions card to answer with. */
  readonly offersState: OffersState;
  /** The engine an offer belongs to, in the screen's words. */
  readonly engineName: (family: FamilyId) => string;
  readonly onRepair: (build: Build) => void;
  readonly onSwitch: (build: Build, offer?: BuildSwitch) => void;
  readonly onCheckAgain: () => void;
  readonly onCancel: (job: JobSnapshot) => void;
  readonly onInstall: (row: Missing) => void;
  readonly onAdopt: (row: Missing) => void;
  readonly onRemove: (build: Build) => void;
  /** Asks to move the models of the build `from` onto the build `to` (EN5). */
  readonly onMove: (from: Build, to: Build) => void;
}

export function SidePanel({ row, overview, product, family, engine, job, onOffers, onCheckNow, offersState, engineName, onRepair, onSwitch, onCheckAgain, onCancel, onInstall, onAdopt, onRemove, onMove }: SidePanelProps) {
  const { t } = useI18n();
  // An engine the library offers no model for on this PC is installed by a button like the others;
  // that nothing then sets a model up for it by a button is said before anyone installs it. Only
  // beside a recommendation the library made: with none at all, nothing is known of any engine.
  const noOffer = row !== null && !row.incompatibleGpu && hasTopPair(product) && pairsOfEngine(product, row.kind === 'build' ? row.runtime.backend : row.backend).length === 0;
  const builds = overview.families.flatMap((entry) => entry.rows.filter((candidate): candidate is Build => candidate.kind === 'build'));
  return (
    <div className="grid min-w-0 gap-(--ib-gap) [@media(min-height:1000px)]:sticky [@media(min-height:1000px)]:top-0">
      {row === null ? null : row.kind === 'build' ? (
        <BuildCard build={row} family={family} product={product} job={job} onRepair={onRepair} onSwitch={onSwitch} onCheckAgain={onCheckAgain} onCancel={onCancel} onRemove={onRemove} sources={row.incompatibleGpu ? [] : moveSources(row, builds)} onMove={(source) => { onMove(source, row); }} />
      ) : isGuided(row, overview.system) ? (
        <GuidedCard row={row} engine={engine} />
      ) : (
        <MissingCard row={row} engine={engine} job={job} onCancel={onCancel} onInstall={onInstall} onAdopt={onAdopt} />
      )}
      {noOffer ? (
        <Note lead={t('engines.noOffer.title')}>
          {t('engines.noOffer.body', { engine })}
        </Note>
      ) : null}
      <VersionsCard
        system={overview.system}
        family={row?.family ?? null}
        offers={overview.offersEnabled}
        state={offersState}
        engineName={engineName}
        onOffers={onOffers}
        onCheckNow={onCheckNow}
      />
    </div>
  );
}
