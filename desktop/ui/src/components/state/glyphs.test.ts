import { describe, expect, it } from 'vitest';

import { GLYPH_NAMES, GLYPH_SHAPES, GLYPH_TONE, MODEL_STATES, downloadArc, silhouette, turns } from './glyphs';

describe('the state glyphs', () => {
  it('state_glyphs_have_distinct_silhouettes: no two glyphs share their drawing', () => {
    const seen = new Map<string, string>();
    for (const name of GLYPH_NAMES) {
      const drawing = silhouette(name);
      const twin = seen.get(drawing);
      expect(twin, `${name} is drawn like ${twin ?? '?'}`).toBeUndefined();
      seen.set(drawing, name);
    }
    expect(seen.size).toBe(GLYPH_NAMES.length);
  });

  it('shares no path data between two states either (a path may repeat only inside one glyph)', () => {
    const owners = new Map<string, string>();
    for (const name of GLYPH_NAMES) {
      for (const shape of GLYPH_SHAPES[name]) {
        if (shape.kind !== 'path' || name === 'dl') continue;
        const earlier = owners.get(shape.d);
        expect(earlier === undefined || earlier === name, `${name} reuses a path of ${earlier ?? '?'}`).toBe(true);
        owners.set(shape.d, name);
      }
    }
  });

  it('draws all seven lifecycle states and the three supporting glyphs', () => {
    expect([...MODEL_STATES]).toEqual(['none', 'loading', 'restoring', 'ready', 'sleeping', 'lent', 'failed']);
    expect(GLYPH_NAMES).toHaveLength(10);
  });

  it('colours only ready and failed; turns only loading and restoring', () => {
    const coloured = GLYPH_NAMES.filter((name) => GLYPH_TONE[name] === 'good' || GLYPH_TONE[name] === 'bad');
    expect(coloured).toEqual(['ready', 'failed']);
    expect(GLYPH_NAMES.filter(turns)).toEqual(['loading', 'restoring']);
  });

  it('loading and restoring still differ when they stand still (arc length and the centre dot)', () => {
    expect(silhouette('loading')).not.toBe(silhouette('restoring'));
    expect(GLYPH_SHAPES.restoring.some((shape) => shape.kind === 'dot')).toBe(true);
    expect(GLYPH_SHAPES.loading.some((shape) => shape.kind === 'dot')).toBe(false);
  });
});

describe('the download arc', () => {
  it('matches the specimen at 38 %', () => {
    expect(downloadArc(38)).toBe('M8 2A6 6 0 0 1 12.11 12.37');
  });

  it('uses the large-arc flag past half and clamps its input', () => {
    expect(downloadArc(75)).toContain('6 6 0 1 1');
    expect(downloadArc(0)).toBe('');
    expect(downloadArc(250)).toBe(downloadArc(100));
    expect(downloadArc(-5)).toBe('');
  });
});
