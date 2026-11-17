// The name of a model and the names an app may send for it, as the page stages them. The catalog
// keeps both on the row: `display_name` (shown to people; the key when blank) and `alias` (a comma
// separated list of lookup names). The catalog refuses a name that two rows claim: an alias that is
// another row's key or alias, a role's name, or the served model id of a row this one does not
// carry (`config::validate_model_identities`). The page checks those before saving, from the rows
// it knows, and the daemon's own refusal still comes back in the bar for what the page cannot see.
// Pure.
import type { Dashboard, ProductSnapshot } from '../../api';

/** The names of the row as the catalog has them. */
export interface SavedIdentity {
  /** `display_name`, else the key. */
  readonly name: string;
  /** `alias` as written. */
  readonly alias: string;
}

/** A row's names, for the check against the others. */
export interface BookRow {
  readonly key: string;
  /** What a person calls it. */
  readonly name: string;
  readonly aliases: readonly string[];
  /** The `served_model_id` the row carries, when it states one. */
  readonly served: string | null;
}

export interface NameBook {
  readonly rows: readonly BookRow[];
  /** The names of the roles: a role is named like no model's name. */
  readonly roles: readonly string[];
}

export type AliasProblem =
  /** No name at all: an app could not ask for the model. */
  | { readonly kind: 'empty' }
  /** `name` already names `owner` (its key, an alias or the id it reports under). */
  | { readonly kind: 'taken'; readonly name: string; readonly owner: string }
  | { readonly kind: 'role'; readonly name: string };

/** What the two rows come to once the drafts are read. */
export interface IdentityState {
  /** The text of the name field. */
  readonly nameText: string;
  /** The text of the alias field. */
  readonly aliasText: string;
  /** The name as the page shows it once saved (the key for an empty one). */
  readonly nameShown: string;
  /** `display_name` to write, or `null` when the draft says what the catalog already says. */
  readonly name: string | null;
  /** `alias` to write, or `null` when there is nothing to change (or the draft is invalid). */
  readonly alias: string | null;
  readonly aliasProblem: AliasProblem | null;
}

/** The lookup names of an alias field: comma separated, trimmed, the empty ones dropped (`config::alias_names`). */
export function aliasNames(alias: string): readonly string[] {
  return alias
    .split(',')
    .map((name) => name.trim())
    .filter((name) => name !== '');
}

function sameNames(a: readonly string[], b: readonly string[]): boolean {
  return a.length === b.length && a.every((name, index) => name === b[index]);
}

function text(value: unknown): string | null {
  return typeof value === 'string' ? value : null;
}

/** The names of the row `key` as its catalog row states them; the window's list fills in what the row leaves out. */
export function savedIdentity(
  key: string,
  catalog: { readonly fields: Readonly<Record<string, unknown>> } | null,
  row: { readonly display_name: string; readonly alias: string },
): SavedIdentity {
  const written = text(catalog?.fields.display_name)?.trim() ?? null;
  const name = written !== null && written !== '' ? written : row.display_name.trim() === '' ? key : row.display_name;
  return { name, alias: text(catalog?.fields.alias) ?? row.alias };
}

/** The names of every row of the window's list and the roles, for the check of a name against the others. */
export function bookOf(dashboard: Pick<Dashboard, 'models'> | null, product: ProductSnapshot | null): NameBook {
  const served = new Map(
    (product?.catalog.models ?? []).flatMap((model) => {
      const id = text(model.fields.served_model_id)?.trim() ?? '';
      return id === '' ? [] : [[model.key, id] as const];
    }),
  );
  return {
    rows: (dashboard?.models.models ?? []).map((row) => ({
      key: row.key,
      name: row.display_name.trim() === '' ? row.key : row.display_name,
      aliases: aliasNames(row.alias),
      served: served.get(row.key) ?? null,
    })),
    roles: Object.keys(dashboard?.models.roles ?? {}),
  };
}

/** What is wrong with the names of `draft` for the row `self`, or `null` when they are fine. */
export function aliasProblemOf(draft: string, self: { readonly key: string; readonly served: string | null }, book: NameBook): AliasProblem | null {
  const names = aliasNames(draft);
  if (names.length === 0) return { kind: 'empty' };
  for (const name of names) {
    if (book.roles.includes(name)) return { kind: 'role', name };
    for (const other of book.rows) {
      if (other.key === self.key) continue;
      // The id another row reports under is its own name, unless this row carries the same id (the family's alias).
      const reports = other.served === name && self.served !== name;
      if (other.key === name || other.aliases.includes(name) || reports) return { kind: 'taken', name, owner: other.name };
    }
  }
  return null;
}

export interface IdentityInput {
  readonly nameText: string | null;
  readonly aliasText: string | null;
  readonly saved: SavedIdentity;
  readonly self: { readonly key: string; readonly served: string | null };
  readonly book: NameBook;
}

/** The two rows as they are shown and as they would be written. */
export function identityOf({ nameText, aliasText, saved, self, book }: IdentityInput): IdentityState {
  const shownName = (draft: string): string => (draft.trim() === '' ? self.key : draft.trim());
  const name = nameText !== null && shownName(nameText) !== shownName(saved.name) ? nameText.trim() : null;
  const problem = aliasText === null ? null : aliasProblemOf(aliasText, self, book);
  const names = aliasText === null ? [] : aliasNames(aliasText);
  const changed = aliasText !== null && problem === null && !sameNames(names, aliasNames(saved.alias));
  return {
    nameText: nameText ?? saved.name,
    aliasText: aliasText ?? saved.alias,
    nameShown: name === null ? saved.name : shownName(name),
    name,
    alias: changed ? names.join(',') : null,
    aliasProblem: problem,
  };
}
