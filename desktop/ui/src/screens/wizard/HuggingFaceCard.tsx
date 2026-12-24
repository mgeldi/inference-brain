// The Hugging Face slot of the model step, beside "Choose a file": a card that says what the
// search is and opens it in place. The search under it is the one "Add a model" has; a suggestion
// that is not on this PC opens it already looking at its own repository.
import { Download, Search, X } from 'lucide-react';
import { useState, type Ref } from 'react';

import type { ProductSnapshot } from '../../api';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { Icon } from '../../components/ui/Icon';
import { useI18n } from '../../i18n/react';
import { HubPage } from '../huggingface/HubView';
import { BrowseList } from '../models/add/BrowseList';
import { FamilyDetail } from '../models/add/FamilyDetail';
import { onHubPage, type ModelBrowser } from '../models/add/useModelBrowser';

interface HuggingFaceCardProps {
  readonly browser: ModelBrowser;
  readonly product: ProductSnapshot;
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  /** The card and its panel together: what a suggestion scrolls to the top. */
  readonly frame: Ref<HTMLDivElement>;
}

export function HuggingFaceCard({ browser, product, open, onOpenChange, frame }: HuggingFaceCardProps) {
  const { t } = useI18n();
  const [all, setAll] = useState(false);
  const { hf, family, choice } = browser;
  return (
    <div ref={frame} className="scroll-mt-4">
      <Card className="mt-4 grid grid-cols-[16px_minmax(0,1fr)_auto] items-center gap-x-3 gap-y-1 px-4 py-3.5">
        <Icon icon={Download} className="text-fg-2" />
        <b className="font-medium">{t('hf.wizard.title')}</b>
        <Button
          className="row-span-2"
          icon={open ? X : Search}
          aria-expanded={open}
          aria-controls="wizard-hf-panel"
          onClick={() => {
            onOpenChange(!open);
          }}
        >
          {open ? t('hf.wizard.close') : t('hf.wizard.open')}
        </Button>
        <span className="col-start-2 text-xs leading-[18px] text-fg-3">{t('hf.wizard.body')}</span>
      </Card>
      {open ? (
        <div id="wizard-hf-panel" className="mt-4">
          {hf.run === null && family !== null && choice !== null ? <FamilyDetail browser={browser} family={family} choice={choice} product={product} offer="inline" />
            : onHubPage(hf) ? <HubPage hf={hf} offer="inline" onBack={hf.closeRepo} />
              : <BrowseList browser={browser} product={product} focus={false} all={all} onShowAll={() => { setAll(true); }} />}
        </div>
      ) : null}
    </div>
  );
}
