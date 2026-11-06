// Which model is "the default" and which "the fallback": the catalog's `default_model` and
// `fallback_model` name a model by key or by alias (docs/configuration.md "Model names"), so the
// name is resolved against the rows before it is compared with a key. Pure: the Models screen and
// Settings read the same answer.

/** A row as far as naming goes. */
export interface NamedModel {
  readonly key: string;
  readonly alias?: string | null;
}

type Settings = Readonly<Record<string, unknown>>;

/** The key `name` stands for (a key, else an alias that exactly one row has), or `null`. */
export function keyOfName(name: string, models: readonly NamedModel[]): string | null {
  const wanted = name.trim();
  if (wanted === '') return null;
  if (models.some((model) => model.key === wanted)) return wanted;
  const byAlias = models.filter((model) => model.alias === wanted);
  return byAlias.length === 1 && byAlias[0] !== undefined ? byAlias[0].key : null;
}

function named(settings: Settings | null, key: string): string | null {
  const value = settings?.[key];
  return typeof value === 'string' && value.trim() !== '' ? value.trim() : null;
}

/**
 * The default model as the saved catalog says it (the snapshot the window just wrote), else as the
 * daemon serves it. A name no row has comes back as it is, so that the screen shows what is set.
 */
export function defaultName(settings: Settings | null, served: string | null): string | null {
  return named(settings, 'default_model') ?? (served === null || served.trim() === '' ? null : served.trim());
}

/** The fallback the catalog names, or `null` for none (the daemon then falls back to the default model). */
export function fallbackName(settings: Settings | null): string | null {
  return named(settings, 'fallback_model');
}

/** `name` as a row's key when it names one, else `name` itself; `null` stays `null`. */
export function shownKey(name: string | null, models: readonly NamedModel[]): string | null {
  return name === null ? null : (keyOfName(name, models) ?? name);
}
