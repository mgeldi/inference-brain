// What the strip of tiles above the build table says: one tile per engine, its state in a word and the
// models that run (or wait) on it, worked out from the same overview the table is drawn from. Pure: no
// React, no words.
import type { FamilyId, Overview } from './model';

/** `active`: a model runs on a build of it. `ready`: a build works. `repair`: every build is broken. `missing`: no build. */
export type TileState = 'active' | 'ready' | 'repair' | 'missing' | 'incompatible';

export interface Tile {
  readonly id: FamilyId;
  readonly state: TileState;
  /** Models of the catalog on its builds, plus those that wait for it. */
  readonly models: number;
  /** A build works and another one is broken: the tile says so beside its state. */
  readonly partRepair: boolean;
  /** The row a click on the tile selects: the first broken build, else the first row. */
  readonly rowKey: string;
}

export function familyTiles(overview: Overview): readonly Tile[] {
  return overview.families.flatMap<Tile>((family) => {
    const builds = family.rows.flatMap((row) => (row.kind === 'build' ? [row] : []));
    const broken = builds.filter((build) => build.status === 'broken');
    const rowKey = (broken[0] ?? family.rows[0])?.key;
    if (rowKey === undefined) return [];
    const models = family.rows.reduce((sum, row) => sum + (row.kind === 'build' ? row.models : row.waiting), 0);
    if (family.rows.every((row) => row.incompatibleGpu)) {
      return [{ id: family.def.id, state: 'incompatible', models, partRepair: false, rowKey }];
    }
    const working = builds.length > broken.length;
    const state: TileState = builds.some((build) => build.status === 'running') ? 'active' : working ? 'ready' : builds.length > 0 ? 'repair' : 'missing';
    return [{ id: family.def.id, state, models, partRepair: working && broken.length > 0, rowKey }];
  });
}
