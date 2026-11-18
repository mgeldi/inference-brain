// The images switch for the fixture build: what each row's `vision` and its offer say, and what the
// action `set_vision` does to them, so that the model page can be played through in a browser the
// way the shell would show it. FIXTURE-ONLY: nothing here is in the production bundle (the dist audit
// finds no trace of it), and every row it describes is synthetic.
//
// `?vision=on|off|fetch|search|flag|flag-unknown|none|own` makes the scenario's model one of
// the states of the page's table, `on-demand`, `off-demand` and `fetch-demand` the three whose reader
// the engine starts with the first picture (Strata), and `on-processor`, `off-processor`, `fetch-processor`
// and `old-processor` those whose reader a helper program runs on the processor (Edge0: it takes no GPU
// memory); `old-processor` is the Edge0 install that predates the helper, whose "on" is refused with
// `vision_encoder_missing`. Without it every row has the state its engine gives it by default.
// `?visionrefusal=no_projector_found|vision_encoder_missing|failed|error|cancelled` makes the switch end in that
// refusal (`failed` is a download that fails its checksum, `error` any other failure, `cancelled` a job the person
// cancelled), `?visionpace=hold` holds the fetch of the picture reader half way, for a look at its progress, and
// `?visionpace=look` holds a reader that has to be looked for before it reports a byte.
import type { Dashboard, JobSnapshot, ModelRow, ProductAction, ProductSnapshot } from './types';
import type { VisionOffer } from './vision';

const MODES = ['on', 'off', 'fetch', 'search', 'flag', 'flag-unknown', 'none', 'own', 'on-demand', 'off-demand', 'fetch-demand', 'on-processor', 'off-processor', 'fetch-processor', 'old-processor'] as const;
export type VisionMode = (typeof MODES)[number];

const REFUSALS = ['no_projector_found', 'vision_encoder_missing', 'failed', 'error', 'cancelled'] as const;
type Refusal = (typeof REFUSALS)[number];

/** What the picture reader of the shipped Strata candidates weighs, in bytes. */
export const READER_BYTES = 907_543_520;
/** llama.cpp's reader stands on the card for as long as the model runs; Strata's starts with the first picture; Edge0's runs on the processor. */
const HERE = { bytes: READER_BYTES, here: true, on_demand: false, on_processor: false } as const;
const TO_FETCH = { bytes: READER_BYTES, here: false, on_demand: false, on_processor: false } as const;
const HERE_ON_DEMAND = { ...HERE, on_demand: true } as const;
const TO_FETCH_ON_DEMAND = { ...TO_FETCH, on_demand: true } as const;
const HERE_ON_PROCESSOR = { ...HERE, on_processor: true } as const;
const TO_FETCH_ON_PROCESSOR = { ...TO_FETCH, on_processor: true } as const;

/** The two facts a row's switch stands on: whether its launch reads images, and what "on" would load. */
export interface VisionFacts {
  readonly reads: boolean | null;
  readonly offer: VisionOffer;
}

const OF_MODE: Readonly<Record<VisionMode, VisionFacts>> = {
  on: { reads: true, offer: { switch: 'projector', can: true, reader: HERE } },
  off: { reads: false, offer: { switch: 'projector', can: true, reader: HERE } },
  fetch: { reads: false, offer: { switch: 'projector', can: true, reader: TO_FETCH } },
  search: { reads: false, offer: { switch: 'projector', can: true, reader: null } },
  flag: { reads: false, offer: { switch: 'flag', can: true, reader: null } },
  'flag-unknown': { reads: false, offer: { switch: 'flag', can: null, reader: null } },
  none: { reads: false, offer: { switch: 'none', can: null, reader: null } },
  own: { reads: null, offer: { switch: 'own', can: null, reader: null } },
  'on-demand': { reads: true, offer: { switch: 'projector', can: true, reader: HERE_ON_DEMAND } },
  'off-demand': { reads: false, offer: { switch: 'projector', can: true, reader: HERE_ON_DEMAND } },
  'fetch-demand': { reads: false, offer: { switch: 'projector', can: true, reader: TO_FETCH_ON_DEMAND } },
  'on-processor': { reads: true, offer: { switch: 'projector', can: true, reader: HERE_ON_PROCESSOR } },
  'off-processor': { reads: false, offer: { switch: 'projector', can: true, reader: HERE_ON_PROCESSOR } },
  'fetch-processor': { reads: false, offer: { switch: 'projector', can: true, reader: TO_FETCH_ON_PROCESSOR } },
  // The reader file is still to fetch: the install that predates the helper program refuses before anything is fetched (`noProgram`).
  'old-processor': { reads: false, offer: { switch: 'projector', can: true, reader: TO_FETCH_ON_PROCESSOR } },
};

function pick<const T extends readonly string[]>(allowed: T, value: string | null): T[number] | null {
  return allowed.find((candidate) => candidate === value) ?? null;
}

/** What an engine's rows show when the page asks for nothing: the way its engine turns images on. */
function defaultsOf(row: Pick<ModelRow, 'backend_kind' | 'vision' | 'capabilities'>): VisionFacts | null {
  const can = row.capabilities.includes('vision') ? true : null;
  switch (row.backend_kind) {
    case 'llama-cpp':
      return { reads: row.vision, offer: { switch: 'projector', can, reader: row.vision === true ? HERE : null } };
    case 'strata':
      return { reads: row.vision, offer: { switch: 'projector', can: true, reader: row.vision === true ? HERE_ON_DEMAND : TO_FETCH_ON_DEMAND } };
    // NInfer and Basalt: one flag states the images and the model file carries the reader (`--vision dynamic`).
    case 'ninfer':
    case 'basalt':
      return { reads: row.vision, offer: { switch: 'flag', can, reader: null } };
    case 'vllm':
    case 'freetoken':
      return OF_MODE.own;
    case 'edge0':
      return { reads: row.vision, offer: { switch: 'projector', can: true, reader: row.vision === true ? HERE_ON_PROCESSOR : TO_FETCH_ON_PROCESSOR } };
    case 'polystrata':
      return OF_MODE.none;
    default:
      return null;
  }
}

/** What the fixture lends the action below. */
export interface VisionHost {
  /** The facts of the row `key` as the page shows them; `null` for a key the catalog does not have. */
  facts(key: string): VisionFacts | null;
  newJob(label: string, status: JobSnapshot['status'], outcome?: { result?: unknown; error?: string }): JobSnapshot;
  patchJob(id: string, patch: Partial<JobSnapshot>): void;
  jobStatus(id: string): JobSnapshot['status'] | null;
  later(milliseconds: number, work: () => void): void;
  /** The rows and the catalog are drawn again with what the action changed. */
  refresh(): void;
}

/** Steps of a download of the picture reader, and where a held one stops. */
const TICKS = 40;
const HOLD_AT = 16;
const TICK_MS = 25;
/** How long a reader nobody has named is looked for before its bytes begin to come. */
const LOOK_MS = 300;

export class VisionFixture {
  private readonly mode: VisionMode | null;
  private readonly refusal: Refusal | null;
  private readonly hold: boolean;
  private readonly look: boolean;
  /** `?vision=old-processor`: the engine install has no picture reader program, so switching on is refused (`vision_encoder_missing`), whatever the reader file. */
  private readonly noProgram: boolean;
  /** The rows the action has changed, by key: they keep what it left. */
  private readonly changed = new Map<string, VisionFacts>();

  constructor(search: string = typeof location === 'undefined' ? '' : location.search) {
    const query = new URLSearchParams(search);
    this.mode = pick(MODES, query.get('vision'));
    this.refusal = pick(REFUSALS, query.get('visionrefusal'));
    this.hold = query.get('visionpace') === 'hold';
    this.look = query.get('visionpace') === 'look';
    this.noProgram = this.mode === 'old-processor';
  }

  /** The facts of `row`, the scenario's model (`page`) being the one `?vision=` is about. */
  private factsOf(row: Pick<ModelRow, 'key' | 'backend_kind' | 'vision' | 'capabilities'>, page: string | null): VisionFacts | null {
    const own = this.changed.get(row.key);
    if (own !== undefined) return own;
    return this.mode !== null && row.key === page ? OF_MODE[this.mode] : defaultsOf(row);
  }

  /** `dashboard` with the rows' `vision` as the facts say it. */
  rows(dashboard: Dashboard, page: string | null): Dashboard {
    const models = dashboard.models.models.map((row) => {
      const facts = this.factsOf(row, page);
      return facts === null ? row : { ...row, vision: facts.reads };
    });
    return { ...dashboard, models: { ...dashboard.models, models } };
  }

  /** `product` with the offer of each catalog row that the dashboard lists. */
  catalog(product: ProductSnapshot, rows: readonly ModelRow[], page: string | null): ProductSnapshot {
    const models = product.catalog.models.map((summary) => {
      const row = rows.find((candidate) => candidate.key === summary.key);
      const facts = row === undefined ? null : this.factsOf(row, page);
      if (facts === null) return summary;
      // A row whose reader is on this PC names it (`mmproj`), as the catalog of a row the product set up does.
      const named = facts.offer.reader?.here === true && summary.fields.mmproj === undefined ? { fields: { ...summary.fields, mmproj: 'mmproj-F16.gguf' } } : {};
      return { ...summary, ...named, vision: facts.offer };
    });
    return { ...product, catalog: { ...product.catalog, models } };
  }

  /** Plays `set_vision`, the one action of the switch; `null` for any other action. */
  play(host: VisionHost, action: ProductAction): string | null {
    if (action.action !== 'set_vision') return null;
    const { key, on } = action;
    const label = `Switch images ${on ? 'on' : 'off'} for ${key}`;
    const facts = host.facts(key);
    const failed = (error: string, code: string | null, stage: JobSnapshot['stage'] = 'queued'): string => {
      const job = host.newJob(label, 'failed', { error, ...(code === null ? {} : { result: { error_code: code, model: key } }) });
      host.patchJob(job.id, { stage });
      return job.id;
    };
    if (facts === null) return failed(`model \`${key}\` is not registered`, null);
    if (facts.offer.switch === 'own' || facts.offer.switch === 'none') return failed('this engine has no switch for images', 'vision_no_switch');
    const fetches = on && facts.offer.switch === 'projector' && facts.offer.reader?.here !== true && action.file === undefined;
    if (this.refusal === 'error') return failed('the catalog is schema 1: run `ib migrate`', null);
    if (on && (this.refusal === 'vision_encoder_missing' || this.noProgram)) return failed('this install has no picture reader program', 'vision_encoder_missing');
    if (fetches && this.refusal === 'no_projector_found' && facts.offer.reader === null) return failed(`no picture reader was found for the model \`${key}\``, 'no_projector_found');
    if (fetches && this.refusal === 'failed') return failed('the picture reader failed its checksum', null, 'verifying');
    const job = host.newJob(label, 'running');
    if (this.refusal === 'cancelled') {
      host.patchJob(job.id, { status: 'cancelled', stage: 'complete', message: 'operation cancelled' });
      return job.id;
    }
    const finish = (): void => {
      this.finish(host, job.id, key, on, facts, action.file);
    };
    if (!fetches) {
      finish();
    } else if (facts.offer.reader === null) {
      // Nobody has named the reader: it is looked for first, with no byte to report, then it comes down.
      if (!this.look) host.later(LOOK_MS, () => { this.fetchReader(host, job.id, READER_BYTES, finish); });
    } else {
      this.fetchReader(host, job.id, facts.offer.reader.bytes ?? READER_BYTES, finish);
    }
    return job.id;
  }

  /** The reader comes down in steps, then the row is written. */
  private fetchReader(host: VisionHost, id: string, total: number, done: () => void): void {
    const step = (index: number): void => {
      if (host.jobStatus(id) !== 'running') return;
      const bytes = Math.round((total / TICKS) * index);
      host.patchJob(id, { stage: 'downloading', downloaded_bytes: bytes, total_bytes: total, progress: bytes / total, message: 'Downloading the picture reader' });
      if (this.hold && index === HOLD_AT) return;
      if (index < TICKS) host.later(TICK_MS, () => { step(index + 1); });
      else done();
    };
    host.patchJob(id, { stage: 'downloading', total_bytes: total, progress: 0, message: 'Downloading the picture reader' });
    host.later(TICK_MS, () => { step(1); });
  }

  /** The row is written: images are as asked, and the reader (fetched or chosen) is here. */
  private finish(host: VisionHost, id: string, key: string, on: boolean, before: VisionFacts, file: string | undefined): void {
    if (host.jobStatus(id) !== 'running') return;
    const { offer } = before;
    const reader =
      on && offer.switch === 'projector'
        ? { bytes: offer.reader?.bytes ?? (file === undefined ? READER_BYTES : null), here: true, on_demand: offer.reader?.on_demand ?? false, on_processor: offer.reader?.on_processor ?? false }
        : offer.reader;
    const changed = before.reads !== on;
    this.changed.set(key, { reads: on, offer: { ...offer, can: on ? true : offer.can, reader } });
    const result = { model: key, vision: on ? 'on' : 'off', changed };
    host.patchJob(id, { status: 'succeeded', stage: 'complete', progress: 1, result, message: changed ? `Images switched ${on ? 'on' : 'off'} for \`${key}\`` : `Images were already as asked for \`${key}\`; nothing was changed` });
    host.refresh();
  }
}
