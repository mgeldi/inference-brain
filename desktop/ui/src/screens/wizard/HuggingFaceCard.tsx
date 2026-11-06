// The Hugging Face slot of the model step, beside "Choose a file": a card that says what the
// search is and opens it in place. The panel under it is the one "Add a model" has; a suggestion
// that is not on this PC opens it already searching for its own repository.
import { Download, Search, X } from 'lucide-react';
import type { Ref } from 'react';

import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { Icon } from '../../components/ui/Icon';
import { useI18n } from '../../i18n/react';
import { HuggingFacePanel } from '../huggingface/HuggingFacePanel';
import type { HuggingFace } from '../huggingface/useHuggingFace';

interface HuggingFaceCardProps {
  readonly hf: HuggingFace;
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  /** The card and its panel together: what a suggestion scrolls to the top. */
  readonly frame: Ref<HTMLDivElement>;
}

export function HuggingFaceCard({ hf, open, onOpenChange, frame }: HuggingFaceCardProps) {
  const { t } = useI18n();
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
          <HuggingFacePanel hf={hf} />
        </div>
      ) : null}
    </div>
  );
}
