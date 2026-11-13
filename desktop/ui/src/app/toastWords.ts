// The words of a toast: the store describes a toast by keys and values, this says them in the
// window's language. A message whose placeholders the values do not fill is never shown with its
// `{name}` left in: a body that cannot be said is dropped, and a toast whose title cannot be said is
// not drawn at all (it is a bug of the caller, which the compiler, `tools/toast-sweep.test.ts` and
// the console line of a development build all point at: `missingValues`). A body that comes out
// blank is not a bug: a refusal with no words has none to show.
import type { ToastData } from '../components/ui/Toast';
import { createI18n, type I18n } from '../i18n';
import type { ToastEntry, ToastValues } from './store';

/** The toast as the window draws it, or `null` when its title cannot be said. `values` is what the entry's own values become (a model's key read as its name). */
export function wordsOfToast(entry: ToastEntry, values: ToastValues | undefined, { said }: Pick<I18n, 'said'>): ToastData | null {
  const title = said(entry.title, values);
  if (title === null) return null;
  const description = entry.description === undefined ? null : said(entry.description, values);
  return {
    id: entry.id,
    kind: entry.kind,
    title,
    ...(description === null ? {} : { description }),
    ...(entry.passes === true ? { passes: true } : {}),
  };
}

const english = createI18n('en');

/**
 * The placeholders of the title and the body of `entry` that its own values do not fill, as
 * `key: {name}`. The placeholders of a message are the same in every language (the catalog test says
 * so), so the English one answers for all.
 */
export function missingValues(entry: Pick<ToastEntry, 'title' | 'description' | 'values'>): readonly string[] {
  const keys = entry.description === undefined ? [entry.title] : [entry.title, entry.description];
  return keys.flatMap((key) => english.unfilled(key, entry.values).map((name) => `${key}: {${name}}`));
}
