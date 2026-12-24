import { describe, expect, it } from 'vitest';

import { de, en } from './index';

// The copy rule that a machine can check (docs/development/copy.md): a status line of the
// Simple view addresses nobody. No "you" in English, no "du" and no "Sie" in German. A status line
// is a state name, a fact beside it, a verdict, an event in a list, a toast title or a step of a
// progress list: the words that say what is, not what to do.

/** Every leaf of a catalog as `dotted.path` to its text; a plural form is `path#one`, `path#other`. */
function leaves(tree: object, prefix = ''): Map<string, string> {
  const found = new Map<string, string>();
  for (const [key, value] of Object.entries(tree) as [string, string | object][]) {
    const path = prefix === '' ? key : `${prefix}.${key}`;
    if (typeof value === 'string') {
      found.set(path, value);
    } else if ('one' in value && 'other' in value && typeof value.one === 'string') {
      found.set(`${path}#one`, value.one);
      found.set(`${path}#other`, typeof value.other === 'string' ? value.other : '');
    } else {
      for (const [inner, text] of leaves(value, path)) found.set(inner, text);
    }
  }
  return found;
}

/**
 * The status-line keys of the Simple view. `group.*` is every key below `group`; anything else is
 * one key (a plural counts as one key). Expert, Engines and the log are technical and not listed.
 */
const STATUS_LINES: readonly string[] = [
  'state.*',
  'live.*',
  'banner.goneTitle',
  'banner.lostTitle',
  'banner.retrying',
  'banner.stillGone',
  'notice.*',
  'quit.title',
  'quit.elapsed',
  'models.countOnPc',
  'models.fitFor',
  'models.fitForGpu',
  'models.fit.*',
  'models.bar.*',
  'models.download.*',
  'models.results',
  'models.added',
  'models.default.done',
  'models.remove.done',
  'models.remove.doneFile',
  'home.head.noModel',
  'home.head.fallbackActive',
  'home.fact.*',
  'home.connect.keyNotRequired',
  'home.connect.modelNone',
  'home.connect.addressUnknown',
  'home.test.waiting',
  'home.test.speedNotReported',
  'home.speed.lastMeasured',
  'home.speed.emptyIdle',
  'home.speed.emptyLoading',
  'home.speed.emptyLent',
  'home.speed.emptySleeping',
  'home.speed.emptyStopped',
  'home.speed.notMeasured',
  'home.memory.gpuSummary',
  'home.memory.contextUnknown',
  'home.memory.saved',
  'home.lease.none',
  'home.lease.asked',
  'home.recent.*',
  'modelDetail.scope',
  'modelDetail.head.notLoaded',
  'modelDetail.head.withMemory',
  'modelDetail.context.running',
  'modelDetail.context.runningDot',
  'modelDetail.context.byRaw',
  'modelDetail.preset.custom',
  'modelDetail.preset.none',
  'modelDetail.thinking.custom',
  'modelDetail.thinking.unset',
  'modelDetail.rail.fits',
  'modelDetail.rail.fitsMeta',
  'modelDetail.rail.tight',
  'modelDetail.rail.tightMeta',
  'modelDetail.rail.tightSpill',
  'modelDetail.rail.tightSpillMeta',
  'modelDetail.rail.nofit',
  'modelDetail.rail.nofitMeta',
  'modelDetail.rail.unknown',
  'modelDetail.rail.summary',
  'modelDetail.rail.summaryUnknown',
  'modelDetail.rail.ramSummary',
  'modelDetail.rail.fixRestDone',
  'modelDetail.rail.working',
  'modelDetail.bar.*',
  'modelDetail.change.*',
  'modelDetail.applied.*',
  'wizard.loading',
  'wizard.steps.*',
  'wizard.check.notRead',
  'wizard.check.wslFound',
  'wizard.check.wslMissing',
  'wizard.check.verdictGpu',
  'wizard.check.verdictNoGpu',
  'wizard.recommend.fact.*',
  'wizard.recommend.role.*',
  'wizard.recommend.speed.*',
  'wizard.recommend.runsOn.*',
  'wizard.recommend.memory.*',
  'wizard.recommend.download.*',
  'wizard.recommend.images.*',
  'wizard.recommend.done.visionFailed',
  'wizard.recommend.engineRoute.*',
  'wizard.recommend.progress.*',
  'wizard.engine.why.*',
  'wizard.engine.note.*',
  'wizard.engine.route.*',
  'wizard.model.cannotRead',
  'wizard.engine.because.*',
  'wizard.model.here',
  'wizard.model.notHere',
  'wizard.model.verdict.*',
  'wizard.load.engine',
  'wizard.load.engineManaged',
  'wizard.load.engineAdopted',
  'wizard.load.engineConfigured',
  'wizard.load.engineConfiguredUnknown',
  'wizard.load.engineWaiting',
  'wizard.load.file.*',
  'wizard.load.start.*',
  'wizard.load.amount',
  'wizard.load.starting',
  'wizard.done.readyGpu',
  'wizard.done.ready',
  'wizard.done.other',
  'wizard.done.displaced',
  'wizard.done.autostartLead',
  'wizard.done.autostartBody',
  'wizard.done.autostartPending',
  'wizard.done.manualLead',
  'settings.general.manualLead',
  'wizard.done.systemWindows',
  'wizard.done.systemOther',
  'preflight.ways.checking',
  'preflight.ways.less.aside',
  'preflight.ways.system.aside',
  'preflight.ways.hook.aside',
  'preflight.rail.*',
  'preflight.footer.measured',
  'preflight.busy.*',
  'modelPicker.why.*',
  'modelPicker.loaded',
  'modelPicker.readyToStart',
  'modelPicker.noneReady',
  'modelPicker.results',
  'roles.state.*',
  'roles.cost.*',
  'roles.editor.changed',
  'roles.rules.lastValue',
  'roles.rules.lastStarted',
  'roles.toast.saved',
  'roles.toast.cleared',
  'activity.gap.*',
  'activity.energy.covered',
  'activity.energy.split',
  'activity.energy.gpuOnly',
  'activity.energy.cpuOnly',
  'energy.summary.covered',
  'energy.summary.none',
  'energy.byModel.*',
  'energy.rates.gpuOnly',
  'energy.rates.measured',
  'energy.rates.approx',
  'energy.rates.few',
  'modelDetail.cost.basis.*',
  'modelDetail.vision.*',
  'activity.speed.notReported',
  'activity.requests.notReported',
  'activity.leases.none',
  'activity.leases.since',
  'activity.leases.after',
  'activity.leases.afterAny',
  'activity.leases.endReturned',
  'activity.leases.endTakenBack',
  'activity.leases.endGone',
  'activity.leases.endExpired',
  'activity.leases.endUnknown',
  'activity.leases.restored',
  'settings.common.restartNeeded',
  'settings.common.nextStart',
  'settings.common.savedRestart',
  'settings.common.savedNextStart',
  'settings.connection.notListening',
  'settings.connection.keyHidden',
  'settings.connection.lanOff',
  'settings.connection.lanOn',
  'settings.connection.regenerateDone',
  'settings.connection.restartDone',
  'settings.connection.stop.notRunning',
  'settings.lending.none',
  'settings.lending.since',
  'settings.credentials.usedBy',
  'settings.credentials.stateStored',
  'settings.credentials.stateNotStored',
  'settings.credentials.stateUnknown',
  'settings.credentials.added',
  'settings.credentials.stored',
  'settings.credentials.removed',
  'settings.api.keyHidden',
  'settings.api.keyNotRequired',
  'settings.api.notListening',
  'settings.api.socketUnknown',
  'settings.api.routingThis',
  'settings.api.routeStatus',
  'settings.api.routeSwitch',
  'settings.api.routeUnload',
  'settings.api.routeLease',
  'settings.api.routeRelease',
  'settings.api.routeEnergy',
  'settings.api.routeEvents',
  'hf.searching',
  'hf.cancelled',
  'hf.fit.*',
  'hf.bar.*',
  'hf.run.stage.*',
  'hf.done.visionOn',
  'hf.done.visionOff',
  'hf.done.visionFailed',
  'recipes.kind.*',
  'recipes.adjusted.*',
  'recipes.needs.*',
  'recipes.block.status.*',
  'recipes.block.lowered',
];

/** Whether `key` (a leaf path, a plural form with `#one` or `#other`) is one that `pattern` names. */
function covers(pattern: string, key: string): boolean {
  const base = key.replace(/#(one|other)$/, '');
  return pattern.endsWith('.*') ? base.startsWith(pattern.slice(0, -1)) : base === pattern;
}

// "You" and its forms; a contraction (you're, you'll) starts with the same word.
const ENGLISH = /\b(you|your|yours|yourself|yourselves)\b/i;
// "du" and the plural "euch"/"euer" in every case (a lower-case "ihr" is also "her" and "their", so
// it is not banned), and the polite "Sie": capitalised, so a status line cannot start with "Sie" for
// "it" or "they" either; it starts with the noun instead, which is the house style anyway.
const GERMAN_INFORMAL = /(?<!\p{L})(du|dich|dir|dein|deine|deinem|deinen|deiner|deines|euch|euer|eure|eurem|euren|eurer)(?!\p{L})/iu;
const GERMAN_POLITE = /(?<!\p{L})(Sie|Ihnen|Ihr|Ihre|Ihrem|Ihren|Ihrer|Ihres)(?!\p{L})/u;

/** The banned form `text` uses, or `null`. */
function secondPerson(text: string, language: 'en' | 'de'): string | null {
  const found = language === 'en' ? ENGLISH.exec(text) : (GERMAN_INFORMAL.exec(text) ?? GERMAN_POLITE.exec(text));
  return found === null ? null : found[0];
}

describe('no_simple_string_uses_second_person_in_a_status_line', () => {
  const catalogs = [
    ['en', leaves(en)],
    ['de', leaves(de)],
  ] as const;

  it('names only keys that exist, and every name reaches at least one', () => {
    const keys = [...leaves(en).keys()];
    const empty = STATUS_LINES.filter((pattern) => !keys.some((key) => covers(pattern, key)));

    expect(empty).toEqual([]);
  });

  it('finds no "you", "du" or "Sie" in a status line of either language', () => {
    const offenders: string[] = [];
    for (const [language, texts] of catalogs) {
      for (const [key, text] of texts) {
        if (!STATUS_LINES.some((pattern) => covers(pattern, key))) continue;
        const form = secondPerson(text, language);
        if (form !== null) offenders.push(`${language} ${key}: “${form}” in “${text}”`);
      }
    }

    expect(offenders).toEqual([]);
  });

  it('checks a fair share of the catalog', () => {
    const checked = [...leaves(en).keys()].filter((key) => STATUS_LINES.some((pattern) => covers(pattern, key)));

    expect(checked.length).toBeGreaterThan(250);
  });

  it('catches the forms it bans and leaves the words that only look like them', () => {
    expect(secondPerson('Your model is ready', 'en')).toBe('Your');
    expect(secondPerson('you’ll see it soon', 'en')).toBe('you');
    expect(secondPerson('Ready · youth-7b · GPU', 'en')).toBeNull();
    expect(secondPerson('Dein Modell ist bereit', 'de')).toBe('Dein');
    expect(secondPerson('Ändern Sie es unten', 'de')).toBe('Sie');
    expect(secondPerson('Gehört Ihnen', 'de')).toBe('Ihnen');
    expect(secondPerson('Ein Dutzend Modelle · Direktstart · dürfen', 'de')).toBeNull();
    expect(secondPerson('sie läuft · ihre Prüfsumme stimmt', 'de')).toBeNull();
  });
});

// PL1: a German screen shows no English sentence the window owns. The catalogs are the window's own
// text, so a value that is a sentence has German words in `de.ts`: a key whose German value repeats
// its English one is a bug. What carries no language of its own may stand in both: a unit, an
// acronym, a number, a path, a route, code, a placeholder, a product name, and the technical
// vocabulary the copy rule keeps technical (Expert, Engines and the log).

/**
 * The words the window uses in both languages: a product's name, an engine's own word, a unit, and
 * the technical vocabulary of the Expert view, the Engines screen and the log (docs/development/copy.md
 * and the copy rule). A word is listed because it names the thing, not because translating it is a trouble.
 */
const SHARED_WORDS: readonly string[] = [
  // The app's own names and the things they name.
  'inference', 'brain', 'hugging', 'face', 'nvidia', 'amd', 'intel', 'apple', 'windows', 'linux',
  'llama', 'strata', 'polystrata', 'edge0', 'basalt', 'ninfer', 'vllm', 'freetoken', 'gguf', 'safetensors', 'wsl',
  // A control's word, kept technical on purpose.
  'engine', 'engines', 'expert', 'sampling', 'slots', 'slot', 'chat', 'prompt', 'gateway', 'hooks',
  'hook', 'sidecar', 'token', 'api', 'socket', 'port', 'logs', 'log', 'info', 'live', 'build',
  'version', 'download', 'format', 'filter', 'name', 'standard', 'system', 'normal', 'compact',
  'large', 'coding', 'start', 'pause', 'details', 'esc', 'tab', 'mo', 'moe', 'mtp', 'n-gram', 'mmproj',
  'upstream', 'vision', 'reasoning', 'threads', 'cpu', 'gpu', 'ram', 'ok', 'pid', 'zoom', 'span',
  // A unit, in both languages the same letters.
  'b', 'kb', 'mb', 'gb', 'tb', 'k', 'm', 's', 'ms', 'min', 'h', 'd', 'w', 'kwh', 'mib', 't/s', 'tokens/s',
  'top-p', 'top-k', 'min-p', 'deutsch', 'english',
];

/** Whether `word` carries no language of its own: a placeholder, code, a number, an acronym, a path,
 * a route, a unit, a product name. */
function isTechnical(word: string): boolean {
  const bare = word.replace(/[()]/g, '');
  if (bare === '') return true;
  if (SHARED_WORDS.includes(bare.toLowerCase())) return true;
  if (/^\{[\w.]+\}/.test(bare)) return true; // a placeholder, with a unit after it: `{count}K`
  if (/^`[^`]*`$/.test(bare)) return true; // code as the engine writes it
  if (/^\d+([.,]\d+)?$/.test(bare)) return true; // a number
  if (bare.length === 1) return true; // B, K, s, W
  if (/^[A-Z][A-Z0-9]{0,5}$/.test(bare)) return true; // GPU, WSL2, HTTP, INFO
  if (/[/:._=%+-]/.test(bare)) return true; // a path, a route, an arrow, a unit, a flag
  return false;
}

/** The words of `text` that are ordinary language: the sentence a window owns. */
function sentenceWords(text: string): readonly string[] {
  return text
    .split(/[\s,;·|]+/u)
    .filter((word) => word !== '')
    .filter((word) => !isTechnical(word));
}

describe('no_german_value_repeats_an_english_sentence', () => {
  const english = leaves(en);
  const german = leaves(de);

  it('finds no key whose German text is the English sentence', () => {
    const copied: string[] = [];
    for (const [key, text] of english) {
      if ((german.get(key) ?? '') !== text) continue;
      if (sentenceWords(text).length === 0) continue; // a unit, a name, code, a template
      copied.push(`${key}: “${text}”`);
    }

    expect(copied).toEqual([]);
  });

  it('catches an English sentence and leaves the technical words that stand in both languages', () => {
    expect(sentenceWords('backend executable missing or not executable')).toEqual(['backend', 'executable', 'missing', 'or', 'not', 'executable']);
    expect(sentenceWords('Engine says: the row states no slot count')).toContain('states');
    expect(sentenceWords('Meldung der Engine: {sentence}')).toContain('der');
    expect(sentenceWords('Fits · 28.1 / 32 GB GPU · 3.9 GB free')).toContain('free');
    expect(sentenceWords('PID {pid}')).toEqual([]);
    expect(sentenceWords('Hugging Face')).toEqual([]);
    expect(sentenceWords('GET /v1/models')).toEqual([]);
    expect(sentenceWords('Ready · Qwen 3.6 · GPU')).toEqual(['Ready', 'Qwen']);
    expect(sentenceWords('28,4 GB · Tokens/s · {count}K')).toEqual([]);
    expect(sentenceWords('Details: {words}')).toEqual([]);
  });

  it('reaches every key of both catalogs', () => {
    expect(german.size).toBe(english.size);
    expect(english.size).toBeGreaterThan(2500);
  });
});
