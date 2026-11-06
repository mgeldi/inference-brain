// The four things of the Simple view, in one card: memory, preset, images, thinking. The Expert
// view adds below this card and never moves it (`controls.ts`).
import { Card } from '../../components/ui/Card';
import { useI18n } from '../../i18n/react';
import { PresetControl, ThinkingControl, VisionControl } from './ChoiceControls';
import { ContextControl } from './ContextControl';
import type { ModelDetail } from './useModelDetail';

export function SimpleCard({ detail }: { readonly detail: ModelDetail }) {
  const { t } = useI18n();
  return (
    <Card aria-label={t('modelDetail.mode.simple')} className="divide-y divide-line [&>*]:px-4 [&>*]:py-5">
      <ContextControl detail={detail} />
      <PresetControl detail={detail} />
      <VisionControl detail={detail} />
      <ThinkingControl detail={detail} />
    </Card>
  );
}
