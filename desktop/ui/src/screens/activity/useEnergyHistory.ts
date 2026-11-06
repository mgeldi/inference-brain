// The energy the Activity card draws: one read of the daemon's ledger per range (`useLedger`), again
// at once when the range or the price changes. The ranges ask for the step the card draws: 5 min as
// ten-second buckets, 1 h as minutes and 24 h as five-minute buckets, and are asked again at a pace
// of their own while the window is shown.
import type { EnergyQuery, EnergyStep } from '../../api/energy';
import { useLedger, type LedgerRead } from '../energy/useLedger';
import { RANGE_MS, type RangeId } from './series';

interface RangeQuery {
  readonly step: EnergyStep;
  /** How often the card asks again. */
  readonly everyMs: number;
}

export const ENERGY_QUERY: Readonly<Record<RangeId, RangeQuery>> = {
  m5: { step: '10s', everyMs: 10_000 },
  h1: { step: '1m', everyMs: 30_000 },
  d1: { step: '5m', everyMs: 60_000 },
};

/** The question for `range` at the moment `nowMs`. */
export function queryOf(range: RangeId, nowMs: number): EnergyQuery {
  return { from_ms: nowMs - RANGE_MS[range], to_ms: nowMs, step: ENERGY_QUERY[range].step };
}

/**
 * The ledger's answer for `range`, while the daemon keeps one (`enabled`). `priceKey` changes when
 * the price does, so the costs are read again at once.
 */
export function useEnergyHistory(range: RangeId, priceKey: string, enabled: boolean): LedgerRead {
  return useLedger({
    enabled,
    key: `${range}|${priceKey}`,
    ask: () => queryOf(range, Date.now()),
    everyMs: ENERGY_QUERY[range].everyMs,
  });
}
