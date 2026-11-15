import { describe, expect, it } from 'vitest';

import { fixturePairs } from '../../../api/fixturePairs';
import { MANUAL_BECAUSE, PAIR_LEADS, PAIR_ROLES, PLACEMENT_KINDS, QUALITY_TIERS, SPEED_CLASSES, type Pair, type PairSpeed } from '../../../api/pairs';
import { NBSP, createI18n } from '../../../i18n';
import { hardwareWords } from '../../recipes/words';
import { choicesOf, listOf } from '../pairs';
import {
  basisWords,
  cautionWords,
  compactWords,
  downloadWords,
  engineWords,
  groundWords,
  judgedWords,
  leadWords,
  leftOutWords,
  manualName,
  manualWords,
  memoryWords,
  nothingWords,
  qualityWords,
  roleWords,
  runsOnWords,
  speedWords,
  tooBigWords,
} from '../pairWords';

// Every code of a pair has words in both languages, the numbers go through the formatters of
// the language, and an estimate is never a number.

const en = createI18n('en');
const de = createI18n('de');

const card32 = fixturePairs('card32');
const top = (): Pair => {
  // The card pair of llama.cpp beside the top (Swift, on Strata, stands in system memory).
  const found = card32.lists[0]?.alternatives[0];
  if (found === undefined) throw new Error('card32 has a first alternative');
  return found;
};

/** A word that is a sentence of the catalog: not the key the translator falls back to, and no `{placeholder}` left. */
function isWords(text: string | null): boolean {
  return text !== null && text !== '' && !text.startsWith('wizard.') && !/\{\w+\}/.test(text);
}

describe('every code is worded in English and in German', () => {
  it('words each role, quality, lead and speed class, and each reason a pair is set up by hand', () => {
    for (const language of [en, de]) {
      for (const role of PAIR_ROLES) expect(isWords(roleWords(language, { role })), `${language.language} ${role}`).toBe(true);
      for (const quality of QUALITY_TIERS) expect(isWords(qualityWords(language, { quality })), `${language.language} ${quality}`).toBe(true);
      for (const lead of PAIR_LEADS) expect(isWords(leadWords(language, { lead })), `${language.language} ${lead}`).toBe(true);
      for (const kind of SPEED_CLASSES) {
        const speed: PairSpeed = { kind: 'estimated', class: kind };
        expect(isWords(speedWords(language, speed)), `${language.language} ${kind}`).toBe(true);
        expect(isWords(speedWords(language, speed, true)), `${language.language} ${kind} short`).toBe(true);
      }
      for (const because of MANUAL_BECAUSE) {
        const pair = { backend: 'strata', setup: { kind: 'manual', because } } as const;
        expect(isWords(manualWords(language, pair)), `${language.language} ${because}`).toBe(true);
      }
    }
  });

  it('gives a code this build does not know no words, instead of a key', () => {
    expect(roleWords(en, { role: 'unknown' })).toBeNull();
    expect(qualityWords(en, { quality: 'unknown' })).toBeNull();
    expect(leadWords(en, { lead: null })).toBeNull();
    expect(leadWords(en, { lead: 'unknown' })).toBeNull();
    expect(speedWords(en, { kind: 'estimated', class: 'unknown' })).toBeNull();
    expect(speedWords(en, { kind: 'unknown' })).toBeNull();
    expect(speedWords(en, null)).toBeNull();
    expect(manualWords(en, { backend: 'strata', setup: { kind: 'manual', because: 'unknown' } })).toBeNull();
    expect(manualWords(en, { backend: 'strata', setup: { kind: 'one_button' } })).toBeNull();
    expect(nothingWords(en, { because: 'unknown' })).toBeNull();
    expect(nothingWords(en, null)).toBeNull();
  });

  it('words the four roles of the design the way the design does', () => {
    expect(roleWords(en, { role: 'recommended' })).toBe('Recommended');
    expect(roleWords(de, { role: 'recommended' })).toBe('Empfohlen');
    expect(roleWords(en, { role: 'better_answers' })).toBe('Better answers');
    expect(roleWords(de, { role: 'smaller_download' })).toBe('Kleinerer Download');
    expect(roleWords(de, { role: 'manual_setup' })).toBe('Von Hand einrichten');
    expect(PLACEMENT_KINDS).toHaveLength(3);
  });
});

describe('the speed', () => {
  it('is a class marked as an estimate, never a number', () => {
    expect(speedWords(en, { kind: 'estimated', class: 'fast' })).toBe('Fast · estimated');
    expect(speedWords(de, { kind: 'estimated', class: 'smooth' })).toBe('Flüssig · geschätzt');
    expect(speedWords(en, { kind: 'estimated', class: 'slow' }, true)).toBe('Slow');
  });

  const measured: Extract<PairSpeed, { kind: 'measured' }> = {
    kind: 'measured',
    tokens_per_second: 118.4,
    build: 'b11200',
    build_differs: true,
    measured_on: '2026-10-30',
    vram_mib: 24576,
    gpu_count: 1,
    ram_mib: 65536,
  };

  it('is the figure and the machine it was measured on, in the recipes screen\'s words', () => {
    const machine = hardwareWords({ provenance: { gpu_count: 1, vram_mib: 24576, ram_mib: 65536, hardware: '' } }, en);
    expect(machine).toBe(`one 24${NBSP}GB graphics card and 64${NBSP}GB of system memory`);
    expect(speedWords(en, { ...measured, build_differs: false }, false, 'measured')).toBe(`118.4 tokens/s · measured on ${machine}`);
    expect(speedWords(de, { ...measured, build_differs: false }, false, 'measured')).toBe(`118,4 Tokens/s · Messung: ${hardwareWords({ provenance: { gpu_count: 1, vram_mib: 24576, ram_mib: 65536, hardware: '' } }, de)}`);
  });

  it('names the build when the figure is not for the one the person gets', () => {
    expect(speedWords(en, measured, false, 'measured')).toMatch(/, build b11200$/);
    expect(speedWords(de, measured, false, 'measured')).toMatch(/, Build b11200$/);
  });

  it('says a similar PC where the measurement does not state its machine, and the figure alone in the compact line', () => {
    expect(speedWords(en, { ...measured, gpu_count: null, vram_mib: null, ram_mib: null, build_differs: false }, false, 'measured')).toBe('118.4 tokens/s · measured on a similar PC');
    expect(speedWords(de, { ...measured, gpu_count: null, vram_mib: null, ram_mib: null, build_differs: false }, false, 'measured')).toBe('118,4 Tokens/s · Messung: ein ähnlicher PC');
    expect(speedWords(en, measured, true, 'measured')).toBe('118.4 tokens/s · measured on the same hardware with build b11200');
    expect(speedWords(en, { ...measured, tokens_per_second: 96, build_differs: false }, true, 'measured')).toBe('96 tokens/s · measured on the same hardware');
    expect(speedWords(en, measured, true, 'curated')).toBe('118.4 tokens/s · comparison measurement with build b11200');
    // A build the person gets, named with its flavour, is not "another build".
    const same = { ...measured, build_differs: false, flavour: 'cuda-13.4' };
    expect(speedWords(de, same, true, 'measured')).toBe('118,4 Tokens/s · gemessen auf gleicher Hardware');
  });
});

describe('the memory, the place and the download', () => {
  it('words the memory as K tokens, and says what it was lowered from', () => {
    const [general] = card32.lists;
    expect(memoryWords(en, top().placement)).toBe('32K tokens');
    expect(memoryWords(de, top().placement)).toBe('32K Tokens');
    const placement = general?.alternatives[0]?.placement;
    const lowered = placement && { ...placement, context: 8192, lowered_from: 32768 };
    expect(memoryWords(en, lowered ?? null)).toBe('8K tokens · lowered from 32K to fit');
    expect(memoryWords(de, lowered ?? null)).toBe('8K Tokens · von 32K gesenkt, damit es passt');
    expect(memoryWords(en, null)).toBeNull();
  });

  it('words where a pair runs, with the figures in GB of the language', () => {
    expect(runsOnWords(en, top().placement, card32.machine)).toBe(`Graphics card · 20.0${NBSP}GB of 31.8${NBSP}GB`);
    expect(runsOnWords(de, top().placement, card32.machine)).toBe(`Grafikkarte · 20,0${NBSP}GB von 31,8${NBSP}GB`);
    const card8 = fixturePairs('card8');
    expect(runsOnWords(en, card8.lists[0]?.top?.placement ?? null, card8.machine)).toBe(`5.9${NBSP}GB graphics card · 16.4${NBSP}GB system memory`);
    const nocard = fixturePairs('nocard');
    expect(runsOnWords(en, nocard.lists[0]?.top?.placement ?? null, nocard.machine)).toBe(`Processor · 5.2${NBSP}GB of 16${NBSP}GB system memory`);
    expect(runsOnWords(de, nocard.lists[0]?.top?.placement ?? null, nocard.machine)).toBe(`Prozessor · 5,2${NBSP}GB von 16${NBSP}GB Arbeitsspeicher`);
    expect(runsOnWords(en, null, card32.machine)).toBeNull();
    expect(runsOnWords(en, { kind: 'card', context: 8192, lowered_from: null, card_mib: null, ram_mib: null, gpu_layers: null }, card32.machine)).toBeNull();
  });

  it('words the download in whole minutes, so that an estimate never reads "24 min 45 s"', () => {
    // The model's 17,730,509,792 bytes and its picture reader's 899,283,680 bytes at 100 Mbit/s are 1491 s, which is 24 min 51 s.
    expect(downloadWords(en, top())).toBe(`17.4${NBSP}GB · about 25${NBSP}min at 100 Mbit/s`);
    expect(downloadWords(de, top())).toBe(`17,4${NBSP}GB · etwa ${de.format.duration(25 * 60_000)} bei 100 Mbit/s`);
    expect(de.format.duration(25 * 60_000)).toMatch(/^25\u00a0/);
    // Below one minute the seconds stay; past an hour the hours come in.
    expect(downloadWords(en, { ...top(), download_bytes: 5_000_000, download_seconds: 40 })).toContain(`about 40${NBSP}s at`);
    expect(downloadWords(en, { ...top(), download_seconds: 5071 })).toContain(`about 1${NBSP}h 25${NBSP}min at`);
  });

  it('says there is nothing to download for a model that is on this PC, and nothing for a size that is not stated', () => {
    expect(downloadWords(en, { ...top(), already_here: 'qwen3-14b', download_bytes: 0, download_seconds: 0 })).toBe('None · the model is on this PC');
    expect(downloadWords(de, { ...top(), already_here: 'qwen3-14b', download_bytes: 0, download_seconds: 0 })).toBe('Keiner · das Modell ist schon auf diesem PC');
    expect(downloadWords(en, { ...top(), size_bytes: null })).toBeNull();
  });

  it('says the files are in the models folder already, whole or in part', () => {
    expect(downloadWords(de, { ...top(), download_bytes: 0, download_seconds: 0, found_bytes: 105_367_159_157 })).toBe(
      'Keiner · Dateien schon im Modellordner',
    );
    const part = downloadWords(en, { ...top(), download_bytes: 5_000_000, download_seconds: 40, found_bytes: 17_000_000_000 }) ?? '';
    expect(part).toContain('left · ');
    expect(part).toContain('already downloaded');
    expect(part).toContain(`about 40${NBSP}s at`);
  });
});

describe('the engine and the line of a card that is not chosen', () => {
  it('says the engine installs by itself, or which version is installed', () => {
    expect(engineWords(en, top())).toBe('llama.cpp · installs by itself');
    expect(engineWords(de, top())).toBe('llama.cpp · installiert sich selbst');
    expect(engineWords(en, { ...top(), engine_installed: 'b11960' })).toBe('llama.cpp b11960 · installed');
    expect(engineWords(de, { ...top(), engine_installed: 'b11960' })).toBe('llama.cpp b11960 · installiert');
    expect(engineWords(en, { ...top(), engine_installed: '' })).toBe('llama.cpp · installed');
    expect(engineWords(en, { ...top(), engine_route: { kind: 'adopt' } })).toBe('llama.cpp');
  });

  it('is quality, speed, memory and size, as in the design', () => {
    const [general] = card32.lists;
    const alternative = general?.alternatives[0];
    expect(alternative && compactWords(en, alternative)).toBe(`Strong · Fast · 32K tokens · 16.5${NBSP}GB`);
    expect(alternative && compactWords(de, alternative)).toBe(`Stark · Schnell · 32K Tokens · 16,5${NBSP}GB`);
    const unjudged = listOf({ pairs: fixturePairs('strata') }, 'general').manual[0];
    expect(unjudged && compactWords(en, unjudged)).toBe('Strong · – · – · –');
    expect(choicesOf(listOf({ pairs: card32 }, 'general'))).toHaveLength(4);
  });
});

describe('the sentences around the list', () => {
  it('says the speeds are estimated, or that a measurement counts', () => {
    expect(basisWords(en, 'estimated')).toMatch(/^Speeds are estimated/);
    expect(basisWords(de, 'estimated')).toMatch(/^Das Tempo ist geschätzt/);
    expect(basisWords(en, 'measured')).toMatch(/^Where a speed was measured/);
    expect(basisWords(en, 'unknown')).toMatch(/^Speeds are estimated/);
  });

  it('says what the list was judged on when it is not one graphics card', () => {
    expect(judgedWords(en, card32.machine)).toBeNull();
    expect(judgedWords(en, fixturePairs('nocard').machine)).toMatch(/^No graphics card found: models run on the processor/);
    expect(judgedWords(de, fixturePairs('nocard').machine)).toMatch(/^Keine Grafikkarte gefunden/);
    const unread = { ...card32.machine, judged_on: { kind: 'processor', because: 'card_memory_unknown' } } as const;
    expect(judgedWords(en, unread as never)).toMatch(/memory could not be read/);
    const several = card32.machine === null ? null : { ...card32.machine, cards: 2 };
    expect(judgedWords(en, several)).toBe('Judged on the largest graphics card.');
    expect(judgedWords(en, null)).toBeNull();
  });

  it('counts the pairs set aside with the plural of the language', () => {
    const first = card32.lists[0];
    if (first === undefined) throw new Error('a list');
    const list = { ...first, left_out: { ...first.left_out, too_big: 1 } };
    expect(leftOutWords(en, list, card32.machine)).toEqual(['1 model of the list needs more memory than this PC has. Under “Choose manually” it is listed with its engine, with a warning.']);
    expect(leftOutWords(de, list, card32.machine)).toEqual(['1 Modell der Liste braucht mehr Speicher, als dieser PC hat. Unter „Selbst wählen“ steht es bei seiner Engine, mit Warnung.']);
    const many = { ...list, left_out: { too_big: 3, too_slow: 1, disk_short: 2, engine_unavailable: 2 } };
    const machine = card32.machine === null ? null : { ...card32.machine, free_disk_bytes: 12 * 1024 ** 3 };
    expect(leftOutWords(en, many, machine)).toEqual([
      '3 models of the list need more memory than this PC has. Under “Choose manually” they are listed with their engine, with a warning.',
      `2 models need more free disk space than the 12${NBSP}GB there are.`,
      '1 model would answer too slowly here.',
      '2 models need an engine this PC cannot run.',
    ]);
    // The free space is the machine's: without it the sentence would have a hole, so it is left out.
    expect(leftOutWords(en, many, null)).toHaveLength(3);
  });

  it('says why nothing fits, with the figures in GB', () => {
    const none = fixturePairs('none');
    const general = nothingWords(en, none.lists[0]?.nothing ?? null);
    expect(general).toBe(`The smallest, Qwen3 0.6B, needs about 2.0${NBSP}GB of system memory; this PC has 1.0${NBSP}GB for models.`);
    expect(nothingWords(de, none.lists[0]?.nothing ?? null)).toBe(`Das kleinste, Qwen3 0.6B, braucht etwa 2,0${NBSP}GB Arbeitsspeicher; dieser PC hat 1,0${NBSP}GB für Modelle.`);
    expect(nothingWords(en, { because: 'too_small', label: 'M', pool: 'card', needs_mib: 6144, have_mib: 4096 })).toBe(`The smallest, M, needs about 6.0${NBSP}GB of graphics card memory; this PC has 4.0${NBSP}GB for models.`);
    expect(nothingWords(de, { because: 'too_small', label: 'M', pool: 'card', needs_mib: 6144, have_mib: 4096 })).toContain('GPU-Speicher');
    const disk = fixturePairs('disk').lists[0]?.nothing ?? null;
    expect(nothingWords(en, disk)).toBe(`Not enough free disk space: Qwen3 30B-A3B Instruct 2507 needs 18.3${NBSP}GB, 1.2${NBSP}GB are free.`);
    expect(nothingWords(de, disk)).toMatch(/^Zu wenig freier Speicherplatz/);
    expect(nothingWords(en, { because: 'memory_unread' })).toBe('The memory of this PC could not be read.');
    expect(nothingWords(de, { because: 'no_candidates' })).toBe('Dieser Build hat für diesen Zweck keine Empfehlung.');
  });

  it('words a commit caution in whole GB, the need rounded up and the free part down', () => {
    // Figures the judge can send (`product::pairs::judge`): the need above the free commit, both in steps of 256 MiB.
    const pair: Pick<Pair, 'cautions'> = { cautions: [{ kind: 'commit_tight', needs_mib: 78592, free_mib: 75520 }] };
    expect(cautionWords(en, pair)[0]).toContain('The model needs about 77 GB of it and of the system memory together, and Windows can provide 73 GB right now.');
    expect(cautionWords(de, pair)[0]).toContain('Das Modell braucht etwa 77 GB davon und vom Arbeitsspeicher zusammen, bereitstellen kann Windows gerade 73 GB.');
    expect(cautionWords(en, { cautions: [{ kind: 'commit_tight', needs_mib: 2304, free_mib: 1792 }] })[0]).toMatch(/needs about 3 GB .* provide 1 GB/);
    expect(cautionWords(en, { cautions: [] })).toEqual([]);
  });

  it('names a pair set up by hand with its engine', () => {
    const manual = listOf({ pairs: fixturePairs('strata') }, 'general').manual[0];
    if (manual === undefined) throw new Error('a manual pair');
    expect(manualName(en, manual)).toBe('Example MoE · Strata');
    expect(manualWords(en, manual)).toMatch(/^Strata needs the model prepared for it first/);
    expect(manualWords(de, manual)).toMatch(/^Strata braucht das Modell erst vorbereitet/);
  });
});

describe('the basis of a pair', () => {
  it('words each basis in both languages, and reads an unknown one as an estimate', () => {
    expect(groundWords(en, { basis: 'curated' })).toBe('Maintainer’s recommendation');
    expect(groundWords(de, { basis: 'measured' })).toBe('Gemessen auf gleicher Hardware');
    expect(groundWords(en, { basis: 'measured' })).toBe('Measured on the same hardware');
    expect(groundWords(en, { basis: 'unknown' })).toBe('Estimated');
  });

  it('words a figure of a pair that is not measured here as a comparison measurement, in the long form too', () => {
    const speed: PairSpeed = { kind: 'measured', tokens_per_second: 96, build: 'b1', build_differs: false, measured_on: '2026-10-30', vram_mib: null, gpu_count: null, ram_mib: null };
    expect(speedWords(en, speed, false, 'curated')).toBe('96 tokens/s · comparison measurement');
    expect(speedWords(en, speed, false, 'estimated')).toBe('96 tokens/s · comparison measurement');
    expect(speedWords(en, speed, false, 'measured')).toBe('96 tokens/s · measured on a similar PC');
  });

  it('keeps the compact line of a pair measured elsewhere a comparison (a 5090 figure on a 4090), and a caller that says no basis never claims the same hardware', () => {
    const speed: PairSpeed = { kind: 'measured', tokens_per_second: 426.5, build: 'b11960', build_differs: false, measured_on: '2026-11-03', vram_mib: 32607, gpu_count: 1, ram_mib: 93184 };
    const pair = choicesOf(listOf({ pairs: fixturePairs('card32') }, 'general'))[0];
    if (pair === undefined) throw new Error('a pair');
    const elsewhere: Pair = { ...pair, speed, basis: 'estimated' };
    expect(compactWords(de, elsewhere)).toContain('Vergleichsmessung');
    expect(compactWords(de, elsewhere)).not.toContain('gleicher Hardware');
    expect(compactWords(en, { ...elsewhere, basis: 'measured' })).toContain('measured on the same hardware');
    expect(speedWords(en, speed, true)).toBe('426.5 tokens/s · comparison measurement');
  });
});

describe('a pair that fits nowhere on this PC', () => {
  it('says what it needs against what this PC has, the need rounded up and what the PC has down', () => {
    const machine = { judged_on: { kind: 'card' as const }, card_mib: 24564, cards: 1, ram_mib: 48742, free_disk_bytes: null };
    expect(tooBigWords(en, { needs_ram_mib: 73984, needs_card_mib: 7644 }, machine)).toBe(`Probably does not fit: needs 73${NBSP}GB of system memory, this PC has 47${NBSP}GB`);
    expect(tooBigWords(de, { needs_ram_mib: 73984, needs_card_mib: 7644 }, machine)).toBe(`Passt wahrscheinlich nicht: braucht 73${NBSP}GB Arbeitsspeicher, dieser PC hat 47${NBSP}GB`);
    expect(tooBigWords(en, { needs_ram_mib: 30000, needs_card_mib: 67278 }, machine)).toBe(`Probably does not fit: needs 66${NBSP}GB of graphics memory, this card has 23${NBSP}GB`);
    expect(tooBigWords(de, { needs_ram_mib: null, needs_card_mib: null }, null)).toBe('Passt wahrscheinlich nicht: braucht mehr Speicher, als dieser PC hat');
  });
});
