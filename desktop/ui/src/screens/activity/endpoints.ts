// The rows of the "Requests" card: one per endpoint the daemon serves. The public model's counts are
// the gateway's own (`request_telemetry.gateway`), which is what a window can always read. The daemon
// publishes no counts for the approval sidecar, so its cells say that they are not counted rather than
// showing zeros. A speed that the engine does not report is "not reported" with the reason the
// engine's kind declares (T-094): for the public model the status names it, for the sidecar the
// product snapshot does, never a zero.
import type { Dashboard, ProductSnapshot } from '../../api';
import { borrowerHoldsGpu, type LiveState } from '../../app/liveState';
import type { GlyphName } from '../../components/state/glyphs';

/** What the speed cell says. */
export type EndpointSpeed =
  | { readonly kind: 'value'; readonly perSecond: number }
  /** The engine declares that it reports no request figures, and why (`code` is the daemon's stable word). */
  | { readonly kind: 'gap'; readonly code: string; readonly reason: string }
  /** Nothing to say: the endpoint has no running model, or the figure has not been measured yet. */
  | { readonly kind: 'none' };

export interface EndpointRow {
  readonly id: string;
  /** `main` or `sidecar`: the card has words for those two; another id is shown as it is. */
  readonly role: 'main' | 'sidecar' | 'other';
  readonly glyph: GlyphName;
  /** The model's shown name, or `null` while no model is loaded there. */
  readonly model: string | null;
  readonly engine: string | null;
  readonly port: number | null;
  readonly running: number | null;
  readonly waiting: number | null;
  readonly total: number | null;
  readonly speed: EndpointSpeed;
}

const GLYPH: Readonly<Partial<Record<LiveState['kind'], GlyphName>>> = {
  ready: 'ready',
  loading: 'loading',
  restoring: 'restoring',
  sleeping: 'sleeping',
  lent: 'lent',
  failed: 'failed',
};

function nameOf(dashboard: Dashboard, key: string | null): string | null {
  if (key === null || key === '') return null;
  const row = dashboard.models.models.find((candidate) => candidate.key === key);
  return row === undefined || row.display_name === '' ? key : row.display_name;
}

function engineOf(dashboard: Dashboard, key: string | null, fallback: string | null): string | null {
  const row = dashboard.models.models.find((candidate) => candidate.key === key);
  // The kind's id first: the card names it (`engineLabel`), and the catalog's `backend` is a label only where a row wrote one.
  const label = row === undefined ? '' : row.backend_kind !== '' ? row.backend_kind : row.backend !== '' ? row.backend : row.engine_family;
  return label !== '' ? label : fallback;
}

/** The states in which the public endpoint is there: serving, coming up, asleep or lent (it wakes on a request). */
const ENDPOINT_STATES: ReadonlySet<LiveState['kind']> = new Set(['ready', 'loading', 'restoring', 'sleeping', 'lent']);

function mainRow(dashboard: Dashboard, live: LiveState, speed: number | null): EndpointRow | null {
  // A borrower holds the card and none of the daemon's models is loaded: `live.model` is only the one
  // last requested, and no endpoint of it exists.
  if (live.model === null || borrowerHoldsGpu(live) || !ENDPOINT_STATES.has(live.kind)) return null;
  const status = dashboard.status;
  const gateway = status.request_telemetry.gateway;
  const gap = status.request_telemetry.gap;
  const serving = live.kind === 'ready';
  return {
    id: 'main',
    role: 'main',
    glyph: GLYPH[live.kind] ?? 'stopped',
    model: live.model.name,
    engine: engineOf(dashboard, live.model.key, status.backend),
    port: status.port,
    running: serving ? gateway.in_flight : null,
    waiting: serving ? status.hibernation.queued_requests : null,
    total: gateway.started,
    speed:
      serving && gap !== null
        ? { kind: 'gap', code: gap.code, reason: gap.reason }
        : serving && speed !== null
          ? { kind: 'value', perSecond: speed }
          : { kind: 'none' },
  };
}

/** What the sidecar's kind declares about its request figures, from the product snapshot: the gap, when it has one. */
function sidecarGap(dashboard: Dashboard, product: ProductSnapshot | null, model: string | null): { code: string; reason: string } | null {
  const kind = dashboard.models.models.find((candidate) => candidate.key === model)?.backend_kind;
  const declared = product?.support.find((entry) => entry.backend === kind)?.request_telemetry ?? null;
  return declared?.gap ?? null;
}

function sidecarRow(dashboard: Dashboard, product: ProductSnapshot | null): EndpointRow | null {
  const process = dashboard.runtime?.approval;
  if (process?.state !== 'running') return null;
  const gap = sidecarGap(dashboard, product, process.model);
  return {
    id: 'sidecar',
    role: 'sidecar',
    glyph: 'ready',
    model: nameOf(dashboard, process.model),
    engine: process.backend,
    port: process.port,
    running: null,
    waiting: null,
    total: null,
    speed: gap === null ? { kind: 'none' } : { kind: 'gap', code: gap.code, reason: gap.reason },
  };
}

/**
 * The endpoint rows: the public model, then the approval sidecar when one runs. `speed` is the
 * mean decode speed the window measured for the public model.
 */
export function endpointRows(dashboard: Dashboard, live: LiveState, product: ProductSnapshot | null, speed: number | null): readonly EndpointRow[] {
  return [mainRow(dashboard, live, speed), sidecarRow(dashboard, product)].flatMap((row) => row ?? []);
}
