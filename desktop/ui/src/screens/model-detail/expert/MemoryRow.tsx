// The memory of the model in the Expert view: the exact size, for the sizes the Simple slider has no
// stop at. It is a row of the typed profile like the others and follows the same gate as the slider:
// a raw argument that states the memory holds it (and the row says which), the library may lock it,
// and an engine with no memory setting has none to type.
import { useI18n } from '../../../i18n/react';
import type { Availability } from '../knobs';
import { ExactSize } from '../ExactSize';
import type { ModelDetail } from '../useModelDetail';
import { AbsentRow, GateNote, XRow } from './parts';
import type { RowGate } from './profile';

export const MEMORY_ROW_ID = 'md-x-memory';

/** The memory's gate as a row's: the same three reasons a row can be held for. */
function gateOf(availability: Availability): RowGate {
  switch (availability.kind) {
    case 'editable':
      return { kind: 'editable' };
    case 'raw':
      return { kind: 'raw', args: [availability.arg] };
    case 'locked':
      return { kind: 'locked', reason: availability.reason, link: '', code: availability.code, field: availability.field, option: availability.option };
    case 'absent':
      return { kind: 'absent' };
  }
}

export function MemoryRow({ detail }: { readonly detail: ModelDetail }) {
  const { t } = useI18n();
  const gate = gateOf(detail.contextAvailability);
  const title = t('modelDetail.context.title');
  const hint = t('modelExpert.memory.hint');
  if (gate.kind === 'absent') return <AbsentRow id={MEMORY_ROW_ID} title={title} hint={hint} />;
  return (
    <XRow id={MEMORY_ROW_ID} title={title} hint={hint}>
      {gate.kind === 'editable' ? <ExactSize detail={detail} disabled={detail.apply.busy} /> : <GateNote gate={gate} />}
    </XRow>
  );
}
