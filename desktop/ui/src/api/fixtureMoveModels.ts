// Moving the models of one runtime onto another, in the fixture build: the `move_models` action of the
// product service (`src/product/service/move_models.rs`), with its refusals and its words, so that what a
// spec sees is what the service would say. Every row that runs on `from` moves onto `to` in one change of
// the snapshot's catalog; a row stays, named with a stable code, when the target's kind cannot read its
// file (`cannot_read`) or the user's own catalog defines it (`shadowed`, `?shadowed=a,b` of the page —
// the fixture's single-layer catalog has no such layer, so the page names the rows); the action fails
// whole for a target that is unknown or has lost its program, a move onto itself, a `from` nothing runs
// on, and a move where no row can go. Fixture-only: nothing here is in the production bundle.
import { isProgramMissing } from './fixtureEngines';
import { setEngineEffect } from './fixtureModelDetail';
import type { JobId, JobSnapshot, ProductAction, ProductSnapshot, RuntimeRegistration } from './types';

/** What the move needs of the fixture. */
export interface MoveHost {
  /** The product snapshot, and a setter that also tells the page. */
  product(): ProductSnapshot;
  setProduct(next: ProductSnapshot): void;
  /** The key of the model that runs now, or `null`. */
  running(): string | null;
  /** Shows the rows on `runtime` in the served model list, as a daemon that reloaded the catalog would. */
  moved(keys: readonly string[], runtime: RuntimeRegistration): void;
  /** The rows the user's own catalog defines (`?shadowed=`). */
  shadowed(): ReadonlySet<string>;
  /** The scripted refusal's words (`refuseNext`), once; a scripted rejection throws. */
  refusal(): string | null;
  newJob(label: string, status: JobSnapshot['status'], outcome?: { result?: unknown; error?: string }): JobSnapshot;
}

/** The rows the page says the user's own catalog defines: `?shadowed=halo-e4b,borealis-27b`. */
export function shadowedRows(search: string): ReadonlySet<string> {
  const asked = new URLSearchParams(search).get('shadowed') ?? '';
  return new Set(asked.split(',').filter((key) => key !== ''));
}

type MoveAction = Extract<ProductAction, { action: 'move_models' }>;

interface Kept {
  readonly model: string;
  readonly code: 'cannot_read' | 'shadowed';
}

/** How many of the rows the sentence of a refusal names, as `KeptModel::sentence` names them. */
const NAMED_ROWS = 5;

const REASON_WORDS: Readonly<Record<Kept['code'], string>> = {
  cannot_read: 'the target cannot read its file',
  shadowed: 'your own catalog defines it',
};

/** The rows with their reasons as the service's sentence says them: up to five, then the count of the rest. */
function keptSentence(kept: readonly Kept[]): string {
  const named = kept
    .slice(0, NAMED_ROWS)
    .map((row) => `${row.model} (${REASON_WORDS[row.code]})`)
    .join(', ');
  const more = kept.length - NAMED_ROWS;
  return more > 0 ? `${named} and ${String(more)} more` : named;
}

function refuse(host: MoveHost, error: string, code: string | null, extra: Record<string, unknown> = {}): JobId {
  return host.newJob('move_models', 'failed', { error, ...(code === null ? {} : { result: { error_code: code, ...extra } }) }).id;
}

/** The refusals that do not depend on a row; `null` when the action may go on. */
function refusedWhole(host: MoveHost, action: MoveAction): JobId | null {
  const product = host.product();
  const target = product.runtimes.find((runtime) => runtime.id === action.to);
  if (action.from === action.to) return refuse(host, `runtime \`${action.to}\` is where those models run already; nothing was changed`, 'same_runtime');
  if (target === undefined) return refuse(host, `runtime \`${action.to}\` is not registered`, null);
  if (isProgramMissing(target.id)) return refuse(host, `runtime executable ${target.program} does not exist`, null);
  if (!product.catalog.models.some((row) => row.runtime_id === action.from)) {
    return refuse(host, `no model runs on runtime \`${action.from}\`; nothing was changed`, 'no_models');
  }
  return null;
}

function move(host: MoveHost, action: MoveAction): JobId {
  const scripted = host.refusal();
  if (scripted !== null) return refuse(host, scripted, null);
  const whole = refusedWhole(host, action);
  if (whole !== null) return whole;
  const before = host.product();
  const target = before.runtimes.find((runtime) => runtime.id === action.to);
  if (target === undefined) return refuse(host, `runtime \`${action.to}\` is not registered`, null);
  const shadowed = host.shadowed();
  let product = before;
  const moved: string[] = [];
  const kept: Kept[] = [];
  for (const row of before.catalog.models.filter((candidate) => candidate.runtime_id === action.from)) {
    if (shadowed.has(row.key)) {
      kept.push({ model: row.key, code: 'shadowed' });
      continue;
    }
    // The same reading the service makes of one row (`set_model_engine`): the only refusal left, once
    // the target is known to be there, is a kind that cannot read the file.
    const effect = setEngineEffect(product, { action: 'set_model_engine', key: row.key, runtime: action.to });
    if (effect.error === null) {
      product = effect.product;
      moved.push(row.key);
    } else {
      kept.push({ model: row.key, code: 'cannot_read' });
    }
  }
  if (moved.length === 0) {
    return refuse(host, `no model of runtime \`${action.from}\` could move to \`${action.to}\`: ${keptSentence(kept)}; nothing was changed`, 'models_kept', {
      from: action.from,
      to: action.to,
      kept,
    });
  }
  host.setProduct(product);
  host.moved(moved, target);
  const active = host.running();
  const running = active !== null && moved.includes(active) ? [active] : [];
  return host.newJob('move_models', 'succeeded', {
    result: { from: action.from, to: action.to, backend: target.backend, moved, kept, running },
  }).id;
}

/** The job of `action` when it is a move of models, else `null` (and nothing is touched). */
export function playMoveModels(host: MoveHost, action: ProductAction): JobId | null {
  return action.action === 'move_models' ? move(host, action) : null;
}
