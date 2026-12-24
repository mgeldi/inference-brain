// What a person typed into the one field of "Add a model": words to search for, a repository (by
// name or as a link of huggingface.co, with the file the link names), a path on this PC, or a link
// that leads to no model. Pure: the window decides what to do with each.
import { isModelId } from '../vllmReleases';

export type Address =
  | { readonly kind: 'words' }
  | { readonly kind: 'repo'; readonly repo: string; readonly file: string }
  | { readonly kind: 'path'; readonly path: string }
  | { readonly kind: 'badLink' };

const HUB = /^(?:https?:\/\/)?(?:www\.)?(?:huggingface\.co|hf\.co)(?:\/|$)/i;
/** First path parts of the site that are no owner of a model. */
const NOT_MODELS: ReadonlySet<string> = new Set(['datasets', 'spaces', 'docs', 'blog', 'papers', 'collections', 'models', 'api', 'settings']);

function decoded(part: string): string {
  try {
    return decodeURIComponent(part);
  } catch {
    return part;
  }
}

function hubLink(text: string): Address {
  const parts = text.replace(HUB, '').replace(/[?#].*$/, '').split('/').filter((part) => part !== '').map(decoded);
  const [owner = '', name = '', view, , ...file] = parts;
  const repo = `${owner}/${name}`;
  if (NOT_MODELS.has(owner.toLowerCase()) || !isModelId(repo)) return { kind: 'badLink' };
  return { kind: 'repo', repo, file: view === 'blob' || view === 'resolve' ? file.join('/') : '' };
}

export function addressOf(typed: string): Address {
  const text = typed.trim();
  if (HUB.test(text)) return hubLink(text);
  if (/^[a-z][a-z\d+.-]+:\/\//i.test(text)) return { kind: 'badLink' };
  if (/^(?:[a-z]:[\\/]|\\\\|\/|~[\\/])/i.test(text)) return { kind: 'path', path: text };
  return isModelId(text) ? { kind: 'repo', repo: text, file: '' } : { kind: 'words' };
}
