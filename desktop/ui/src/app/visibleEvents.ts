import type { DaemonEvents } from '../api';

type Event = DaemonEvents['events'][number];

/** A requested unload records both process termination and the completed unload. */
export function visibleEvents(log: DaemonEvents | null | undefined): Event[] {
  const events = [...(log?.events ?? [])].sort((a, b) => b.timestamp_ms - a.timestamp_ms || b.id - a.id);
  const unloaded = new Set<string>();
  return events.filter((event) => {
    if (event.model === null || event.model === '') return true;
    if (event.kind === 'model_unloaded' && event.severity === 'info') unloaded.add(event.model);
    if (event.kind === 'model_started') unloaded.delete(event.model);
    if (event.kind !== 'model_stopped') return true;
    const paired = unloaded.delete(event.model);
    return !paired || event.severity !== 'info';
  });
}
