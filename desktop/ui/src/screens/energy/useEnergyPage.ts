// The ledger's answer for the period the Energy page shows (`useLedger`): one read per period and
// per price; while the period holds now it is read again every minute, and a period that is over is
// read once, and again only while it has not been answered.
import { useLedger, type LedgerRead } from './useLedger';
import { holds, type Period } from './period';

/** How often a period that holds now is read again. */
export const ENERGY_PAGE_EVERY_MS = 60_000;

/** The ledger's answer for `period`, while the daemon keeps one (`enabled`); `priceKey` changes when the price does. */
export function useEnergyPage(period: Period, priceKey: string, enabled: boolean): LedgerRead {
  const { fromMs, toMs, step } = period;
  return useLedger({
    enabled,
    key: `${String(fromMs)}|${String(toMs)}|${step}|${priceKey}`,
    ask: () => ({ from_ms: fromMs, to_ms: toMs, step }),
    everyMs: holds({ fromMs, toMs }, Date.now()) ? ENERGY_PAGE_EVERY_MS : null,
  });
}
