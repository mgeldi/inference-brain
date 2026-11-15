import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { fixturePairs } from '../../../api/fixturePairs';
import type { Pair, PairSpeed } from '../../../api/pairs';
import { OptionGroup } from '../../../components/domain/OptionCard';
import { I18nProvider } from '../../../i18n/react';
import { PairCard } from '../PairCard';

// The card says what a pair's recommendation rests on, never calls a comparison figure "measured on"
// this PC, and only the top of the whole list carries "Recommended".

const found = fixturePairs('card32').lists[0]?.top;
if (found === undefined || found === null) throw new Error('card32 has a top');
const base: Pair = found;
const foreign: PairSpeed = {
  kind: 'measured',
  tokens_per_second: 118.4,
  build: 'b11200',
  build_differs: false,
  measured_on: '2026-10-30',
  vram_mib: 24576,
  gpu_count: 1,
  ram_mib: 65536,
};

function html(pair: Pair, top: boolean, language: 'en' | 'de' = 'en'): string {
  return renderToStaticMarkup(
    <I18nProvider language={language}>
      <OptionGroup label="g" value={pair.id}>
        <PairCard pair={pair} machine={null} chosen top={top} />
      </OptionGroup>
    </I18nProvider>,
  );
}

describe('the basis of a pair in its card', () => {
  it('shows the label of each basis as a fact, in both languages', () => {
    const words = { measured: ['Measured on the same hardware', 'Gemessen auf gleicher Hardware'], curated: ['Maintainer’s recommendation', 'Empfehlung des Maintainers'], estimated: ['Estimated', 'Geschätzt'] } as const;
    for (const basis of ['measured', 'curated', 'estimated'] as const) {
      expect(html({ ...base, basis }, true)).toContain(`data-fact="basis"`);
      expect(html({ ...base, basis }, true)).toContain(words[basis][0]);
      expect(html({ ...base, basis }, true, 'de')).toContain(words[basis][1]);
    }
  });

  it('keeps the comparison wording for a figure from another machine unless the basis is measured', () => {
    for (const basis of ['curated', 'estimated', 'unknown'] as const) {
      const out = html({ ...base, basis, speed: foreign }, true);
      expect(out, basis).toContain('comparison measurement');
      expect(out, basis).not.toContain('measured on');
    }
    expect(html({ ...base, basis: 'measured', speed: foreign }, true)).toContain('measured on');
  });
});

describe('the Recommended tag', () => {
  it('is on the top of the list only; another engine\'s pick shows none, a curated role stays', () => {
    const pick: Pair = { ...base, role: 'recommended' };
    expect(html(pick, true)).toContain('data-role="recommended"');
    expect(html(pick, false)).not.toContain('data-role="recommended"');
    expect(html(pick, false)).not.toContain('Recommended');
    expect(html(pick, true)).toContain('bg-primary');
    expect(html({ ...base, role: 'faster' }, false)).not.toContain('bg-primary');
    for (const role of ['balanced', 'faster', 'better_answers'] as const) expect(html({ ...base, role }, false)).toContain(`data-role="${role}"`);
  });
  it('tells an engine whose only pair is a legacy one as a plain "Older model" tag', () => {
    const out = html({ ...base, role: 'older_model' }, false);
    expect(out).toContain('data-role="older_model"');
    expect(out).toContain('Older model');
    expect(out).not.toContain('bg-primary');
  });
});

describe('the order of the chosen card', () => {
  const order = (out: string): string[] => [...out.matchAll(/data-fact="(\w+)"/g)].map((m) => m[1] ?? '');

  it('says why first, then places the pair, then lists the other facts', () => {
    const pick: Pair = { ...base, licence: 'apache-2.0' };
    expect(order(html(pick, true))).toEqual(['why', 'runsOn', 'answers', 'speed', 'basis', 'memory', 'download', 'images', 'engine', 'licence']);
    expect(order(html(pick, false))).not.toContain('why');
  });

  it('writes the licence in words', () => {
    expect(html({ ...base, licence: 'apache-2.0' }, true)).toContain('Apache 2.0');
    expect(html({ ...base, licence: 'mit' }, true)).toContain('>MIT<');
    expect(html({ ...base, licence: 'other' }, true)).toContain('The provider’s own licence');
    expect(html({ ...base, licence: 'other' }, true, 'de')).toContain('Eigene Lizenz des Anbieters');
    expect(html({ ...base, licence: 'bsd-3' }, true)).toContain('bsd-3');
  });
});

describe('the commit caution beside a card', () => {
  const cautious: Pair = { ...base, cautions: [{ kind: 'commit_tight', needs_mib: 78592, free_mib: 75520 }] };

  it('is a warning with a lead, about the fixed page file and not about fitting, in both languages', () => {
    const en = html(cautious, true);
    expect(en).toContain('bg-warn-soft');
    expect(en).toContain('Page file too small.');
    expect(en).toContain('The model needs about 77 GB of it and of the system memory together, and Windows can provide 73 GB right now.');
    expect(en.slice(en.indexOf('data-caution'))).not.toMatch(/fit|RAM/);
    expect(html(cautious, true, 'de')).toContain('Auslagerungsdatei zu klein.');
    expect(html(base, true)).not.toContain('bg-warn-soft');
  });

  it('is shown only on the chosen card, which names it as its description; a folded card shows nothing', () => {
    const folded = renderToStaticMarkup(
      <I18nProvider language="en">
        <OptionGroup label="g" value="another">
          <PairCard pair={cautious} machine={null} chosen={false} top />
        </OptionGroup>
      </I18nProvider>,
    );
    expect(folded).not.toContain('data-caution');
    expect(folded).not.toContain('bg-warn-soft');
    expect(folded).not.toContain('aria-describedby');
    const chosen = html(cautious, true);
    const id = /aria-describedby="([^"]+)"/.exec(chosen)?.[1];
    expect(id).toBeDefined();
    expect(chosen).toContain(`id="${id ?? ''}"`);
    expect(chosen).toContain('data-caution');
  });
});

describe('the low-RAM mode', () => {
  const placement = { kind: 'experts_in_memory', context: 32768, lowered_from: null, card_mib: 21000, ram_mib: 24000, gpu_layers: null } as const;
  it('is said in one sentence where the pair reads part of the model from the SSD', () => {
    const low: Pair = { ...base, placement: { ...placement, low_ram: true } };
    expect(html(low, true)).toContain('data-fact="lowRam"');
    expect(html(low, true)).toContain('from the SSD');
    expect(html(low, true, 'de')).toContain('von der SSD');
  });
  it('is not said for a pair that holds its experts in memory', () => {
    expect(html({ ...base, placement: { ...placement } }, true)).not.toContain('data-fact="lowRam"');
    expect(html({ ...base, placement: { ...placement, low_ram: false } }, true)).not.toContain('data-fact="lowRam"');
  });
});
