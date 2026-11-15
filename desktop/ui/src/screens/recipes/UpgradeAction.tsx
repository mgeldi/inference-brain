// What the setup of a model that is here would still add (`Pair.upgrade` of the library: Swift's
// draft layers, MTP, for a row set up before they shipped or whose MTP steps failed). The model stays
// set up and usable; its card menu and its page offer one small action, with the bytes the steps not
// done fetch, which opens the setup's recommendation step with that pair chosen: the one button
// there shows the size and time before it starts, its progress, and what came of it.
import { Rocket } from 'lucide-react';
import { useNavigate } from 'react-router';

import type { ModelRow, PurposeList } from '../../api';
import { WIZARD } from '../../app/routes';
import { Button } from '../../components/ui/Button';
import type { I18n } from '../../i18n';
import { useI18n } from '../../i18n/react';
import { bytesText } from '../models/words';
import type { WizardAsk } from '../wizard/nav';
import { pairOfRow } from './pairRows';

/** The upgrade of the catalog row `row`: the pair whose setup brings it up to date, and the bytes it fetches. */
export interface Upgrade {
  readonly pairId: string;
  readonly bytes: number;
  /** Whether it would add draft layers (MTP): the candidate's own line loads them. */
  readonly draftLayers: boolean;
}

/** The upgrade the recommendation offers for `row`, `null` when its pair needs none or is not this row's. */
export function upgradeOf(lists: readonly PurposeList[], row: Pick<ModelRow, 'key' | 'file' | 'model_ref'>): Upgrade | null {
  const pair = pairOfRow(lists, row);
  if (pair?.upgrade?.key !== row.key) return null;
  return { pairId: pair.id, bytes: pair.upgrade.download_bytes, draftLayers: pair.upgrade.draft_layers };
}

/** The action's words: what it does and what it fetches. */
export function upgradeLabel(i18n: I18n, upgrade: Upgrade): string {
  return upgrade.bytes > 0 ? i18n.t('models.upgrade.action', { size: bytesText(upgrade.bytes, i18n) }) : i18n.t('models.upgrade.actionNoSize');
}

/** A function that opens the setup's recommendation step with the upgrade's pair chosen. */
export function useOpenUpgrade(): (upgrade: Upgrade) => void {
  const navigate = useNavigate();
  return (upgrade) => {
    const ask: WizardAsk = { step: 'recommend', pair: upgrade.pairId };
    void navigate(WIZARD.path, { state: ask });
  };
}

/** The action as a small button, for the model page. */
export function UpgradeButton({ upgrade }: { readonly upgrade: Upgrade }) {
  const i18n = useI18n();
  const open = useOpenUpgrade();
  return (
    <Button
      size="sm"
      variant="ghost"
      icon={Rocket}
      data-upgrade={upgrade.pairId}
      onClick={() => {
        open(upgrade);
      }}
    >
      {upgradeLabel(i18n, upgrade)}
    </Button>
  );
}
