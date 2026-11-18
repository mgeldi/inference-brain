// The six engines at a glance, above the build table: one tile each with its state in a word. A tile
// selects the engine's row (the broken build first); the table and the panel do the rest. Hidden in a
// low window, where the table needs the height.
import { StateGlyph } from '../../components/state/StateGlyph';
import type { GlyphName } from '../../components/state/glyphs';
import { useI18n } from '../../i18n/react';
import { familyTiles, type Tile, type TileState } from './families';
import type { Overview } from './model';
import { familyName } from './words';

const GLYPH: Record<TileState, GlyphName> = { active: 'ready', ready: 'ready', repair: 'failed', missing: 'none', incompatible: 'stopped' };

export function FamilyStrip({ overview, selected, onSelect }: { readonly overview: Overview; readonly selected: string | null; readonly onSelect: (rowKey: string) => void }) {
  const i18n = useI18n();
  const { t, tn } = i18n;
  const tiles = familyTiles(overview);
  const own = (tile: Tile): boolean => overview.families.some((family) => family.def.id === tile.id && family.rows.some((row) => row.key === selected));
  return (
    <ul
      aria-label={t('engines.strip.label')}
      className="m-0 mb-4 grid list-none grid-cols-6 gap-2 p-0 max-[1239px]:grid-cols-3 max-[639px]:grid-cols-2 [@media(max-height:600px)]:hidden"
    >
      {tiles.map((tile) => (
        <li key={tile.id} className="min-w-0">
          <button
            type="button"
            data-family={tile.id}
            aria-pressed={own(tile)}
            onClick={() => {
              onSelect(tile.rowKey);
            }}
            className="grid w-full gap-0.5 rounded-lg border border-line bg-surface px-3 py-2 text-left hover:border-line-strong aria-pressed:border-line-strong"
          >
            <span className="flex min-w-0 items-center gap-2">
              <StateGlyph name={GLYPH[tile.state]} />
              <span className="truncate text-sm font-medium">{familyName(i18n, tile.id)}</span>
            </span>
            <span className="text-xs text-fg-2">{t(tile.state === 'incompatible' ? 'engines.status.incompatible' : `engines.strip.${tile.state}`)}</span>
            <span className={tile.partRepair ? 'text-xs text-warn-fg' : 'text-xs text-fg-3'}>
              {tile.partRepair ? t('engines.strip.partRepair') : tile.models > 0 ? tn('engines.strip.models', tile.models) : t('engines.strip.noModels')}
            </span>
          </button>
        </li>
      ))}
    </ul>
  );
}
