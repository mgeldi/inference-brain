// The roles of the fixture build: the table the daemon would publish (`models.roles`) moved by the
// two role actions the way the product service moves the user catalog, the sentences it refuses
// with, and the day's figures in the shape the daemon answers (`roleUsage.ts`). Fixture-only:
// nothing here is in the production bundle.
import type { RoleUsage } from './roleUsage';
import type { Dashboard, JobSnapshot, ProductAction } from './types';

/** One role as the dashboard carries it: the catalog key it dispatches to and the mode it asks. */
export interface RoleWire {
  readonly model: string;
  readonly mode: string | null;
}

export type RoleTable = Readonly<Record<string, RoleWire>>;

/** The user catalog the writes land in, as the product service names it for a person. */
export const FIXTURE_USER_CATALOG = '~/.config/inference-brain/catalog.toml';

/** The models a role may name, as the catalog lists them: the key and whether it has runtime modes. */
export interface RoleModel {
  readonly key: string;
  readonly modes: boolean;
}

/** What the role actions need of the fixture. */
export interface RoleHost {
  /** The role table served now. */
  roles(): RoleTable;
  setRoles(table: RoleTable): void;
  models(): readonly RoleModel[];
  /** The scripted refusal of the next mutation, in its words, or `null`. A rejection of the command throws. */
  refusal(): string | null;
  newJob(label: string, status: JobSnapshot['status'], outcome?: { result?: unknown; error?: string }): JobSnapshot;
}

/** `dashboard` with `table` as its role table; `null` leaves the scenario's own. */
export function withRoles(dashboard: Dashboard, table: RoleTable | null): Dashboard {
  if (table === null) return dashboard;
  return { ...dashboard, models: { ...dashboard.models, roles: { ...table } } };
}

/** The role table of a dashboard, as plain data. */
export function tableOf(dashboard: Dashboard): RoleTable {
  return Object.fromEntries(Object.entries(dashboard.models.roles).map(([name, role]) => [name, { model: role.model, mode: role.mode }]));
}

/** The roles in name order, as the daemon's map keeps them. */
function sorted(table: RoleTable): RoleTable {
  return Object.fromEntries(Object.entries(table).sort(([left], [right]) => (left < right ? -1 : left > right ? 1 : 0)));
}

/** What the loader of the daemon says about a candidate catalog it will not take. */
function refused(reason: string): string {
  return `${FIXTURE_USER_CATALOG} would not load with this role: ${reason}`;
}

function setRole(host: RoleHost, name: string, model: string, mode: string | null): string {
  const words = host.refusal();
  if (words !== null) return host.newJob('set_role', 'failed', { error: words }).id;
  const row = host.models().find((candidate) => candidate.key === model);
  if (row === undefined) {
    return host.newJob('set_role', 'failed', { error: refused(`role \`${name}\` names model \`${model}\`, which is not in the catalog`) }).id;
  }
  if (mode !== null && !row.modes) {
    return host.newJob('set_role', 'failed', { error: refused(`role \`${name}\` asks mode \`${mode}\` of model \`${model}\`, which has no runtime modes`) }).id;
  }
  const others = Object.entries(host.roles())
    .filter(([other, role]) => other !== name && role.model === model)
    .map(([other, role]) => ({ name: other, model: role.model, mode: role.mode }));
  host.setRoles(sorted({ ...host.roles(), [name]: { model, mode } }));
  const result = {
    role: name,
    model,
    mode,
    path: FIXTURE_USER_CATALOG,
    other_roles: others,
    mode_conflict: others.some((other) => other.mode !== mode),
  };
  return host.newJob('set_role', 'succeeded', { result }).id;
}

function clearRole(host: RoleHost, name: string): string {
  const words = host.refusal();
  if (words !== null) return host.newJob('clear_role', 'failed', { error: words }).id;
  const table = host.roles();
  if (!(name in table)) {
    return host.newJob('clear_role', 'failed', { error: `role \`${name}\` is not a role of ${FIXTURE_USER_CATALOG}` }).id;
  }
  host.setRoles(Object.fromEntries(Object.entries(table).filter(([other]) => other !== name)));
  return host.newJob('clear_role', 'succeeded', { result: { role: name, path: FIXTURE_USER_CATALOG } }).id;
}

/** Plays a role action and returns its job id, or `null` for an action that is not one. */
export function playRoleAction(host: RoleHost, action: ProductAction): string | null {
  if (action.action === 'set_role') return setRole(host, action.name, action.model, action.mode);
  if (action.action === 'clear_role') return clearRole(host, action.name);
  return null;
}

/** The requests of the day the mockup draws, by role; a role it does not know has had none. */
const REQUESTS: Readonly<Record<string, number>> = {
  orchestrator: 412,
  worker: 1284,
  swarm: 96,
  coder: 0,
  approval: 212,
};

/** The pair the day's last switch moved between, as the daemon states it: the **catalog keys** of two
 * models of the scenarios (`ROLES` of the generator), and not role names; the role that asked for it
 * is `role`. */
const LAST_FROM = 'borealis-27b';
const LAST_TO = 'aster-35b-a3b';

/** What the daemon counts, in the shape the daemon answers (T-09L): requests per role and the day's
 * routed switches. The mockup's figures, and nothing else of it changes: the counts that stand since
 * the start are the day's, because the fixture has one day. */
export function fixtureUsage(roles: RoleTable, now: number): RoleUsage {
  const requests = Object.fromEntries(Object.keys(roles).map((name) => [name, REQUESTS[name] ?? 0]));
  return {
    requests,
    requests_total: requests,
    switches: {
      today: 7,
      since_start: 7,
      last: { at_ms: now - 2 * 3_600_000, from: LAST_FROM, from_mode: null, to: LAST_TO, to_mode: null, role: 'orchestrator' },
      refused: 2,
      refused_since_start: 2,
    },
  };
}
