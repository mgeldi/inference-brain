// The words and figures of the Hugging Face panel, put together from the catalog and the library's
// own data, so that a component holds no string.
import type { HubFile, ModelFolder, RepoHit } from '../../api/huggingface';
import type { I18n } from '../../i18n';
import type { Verdict } from '../models/words';
import { bytesText as modelBytesText } from '../models/words';
import { numberFormat } from '../../lib/intl';
import { SPACE, MIDDLE_DOT } from '../../lib/symbols';
import { engineLabel } from '../engines/words';
import { FOLDER_BLOCK_KEY, FOLDER_REFUSAL_KEY, type FolderBlock, type FolderOffer, type FolderRefusal } from './folder';
import type { RepoFit } from './model';
import { quantOf } from './model';

export function bytesText(bytes: number, i18n: I18n): string {
  return modelBytesText(bytes, i18n);
}

/** `1.2M`, `340`, `12K`: a count of downloads or likes, in the language's own compact form. */
export function compact(i18n: I18n, value: number): string {
  return numberFormat(i18n.locale, { notation: 'compact', maximumFractionDigits: 1 }).format(value);
}

/** The name of the repository `id` (`owner/name`) without its owner. */
export function nameOfRepo(id: string): string {
  return id.split('/').slice(1).join('/') || id;
}

/** The repository's name without its owner. */
export function nameOf(repo: RepoHit): string {
  return nameOfRepo(repo.repo);
}

/** The repository's owner. */
export function ownerOf(repo: RepoHit): string {
  return repo.repo.split('/')[0] ?? '';
}

/** "owner · 1.2M downloads · 340 likes", the second line of a result. */
export function popularity(repo: RepoHit, i18n: I18n): string {
  const parts = [
    i18n.t(repo.downloads === 1 ? 'hf.count.download' : 'hf.count.downloads', { shown: compact(i18n, repo.downloads) }),
    i18n.t(repo.likes === 1 ? 'hf.count.like' : 'hf.count.likes', { shown: compact(i18n, repo.likes) }),
  ];
  return parts.join(`${SPACE}${MIDDLE_DOT}${SPACE}`);
}

/**
 * The fit verdict of a result in words, with the tone that draws it. It is the file's size against
 * the whole card, not the Models screen's placement (the launch with its context against what is
 * free now), so its words say "file" and the tooltip says which check it is.
 */
export function fitVerdict(fit: RepoFit, i18n: I18n): Verdict {
  switch (fit.kind) {
    case 'gpu':
      return { tone: 'good', label: i18n.t('hf.fit.gpu'), detail: i18n.t('hf.fit.check') };
    case 'system':
    case 'spill':
      return { tone: 'half', label: i18n.t('hf.fit.system'), detail: i18n.t('hf.fit.check') };
    case 'none':
      return { tone: 'no', label: i18n.t('hf.fit.none') };
    case 'unknown':
      return { tone: 'idle', label: i18n.t('hf.fit.unknown') };
    case 'unread':
      return { tone: 'idle', label: i18n.t('hf.fit.unread') };
    case 'unsupported':
      return { tone: 'no', label: i18n.t('hf.fit.unsupported') };
    case 'folderYes':
      return { tone: 'good', label: i18n.t('hf.fit.folderYes'), detail: i18n.t('hf.fit.folderCheck') };
    case 'folderNo':
      return { tone: 'no', label: i18n.t('hf.fit.none'), detail: i18n.t('hf.fit.folderCheck') };
    case 'folderLikely':
      return { tone: 'good', label: i18n.t('hf.fit.folderLikely'), detail: i18n.t('hf.fit.folderEstimated') };
    case 'folderUnlikely':
      return { tone: 'no', label: i18n.t('hf.fit.folderUnlikely'), detail: i18n.t('hf.fit.folderEstimated') };
    case 'folderUnknown':
      return { tone: 'idle', label: i18n.t('hf.fit.unknown') };
  }
}

/** What the bar reads out. */
export function fitBarLabel(fit: RepoFit, i18n: I18n): string {
  if (fit.file === null) return i18n.t('hf.bar.none');
  const size = bytesText(fit.file.bytes, i18n);
  const key = fit.kind === 'none' ? 'hf.bar.smallest' : fit.kind === 'spill' ? 'hf.bar.spill' : 'hf.bar.chosen';
  return i18n.t(key, { quant: quantOf(fit.file), size });
}

/** " · 25.1 GB": the size after a quant's name, the part of a result that never gives way. */
export function sizeAfterQuant(file: HubFile, i18n: I18n): string {
  return `${SPACE}${MIDDLE_DOT}${SPACE}${bytesText(file.bytes, i18n)}`;
}

/** "Q5_K_M · 25.1 GB": the quant and the size a result offers. */
export function quantSize(file: HubFile, i18n: I18n): string {
  return `${quantOf(file)}${sizeAfterQuant(file, i18n)}`;
}

/** The first digits of a SHA-256, enough to read it aloud; the whole value is its tooltip. */
export function shortDigest(digest: string): string {
  return digest.slice(0, 12);
}

/** "98.1 GB in 68 files": what a model folder weighs, which is the sum of the files its download takes. */
export function folderSize(folder: ModelFolder, i18n: I18n): string {
  return i18n.tn('hf.folder.size', folder.files, { size: bytesText(folder.bytes, i18n) });
}

/** "Edge0 folder": what the result is, in the tag beside its name. */
export function folderTag(folder: ModelFolder, i18n: I18n): string {
  return i18n.t('hf.folder.tag', { engine: engineLabel(i18n, folder.engine) });
}

/** The commit as a person reads it aloud: the first seven digits, as git shortens it. */
export function commitText(revision: string): string {
  return revision.slice(0, 7);
}

/** The words of what stops the setup of a folder, with the figures they name. */
export function folderBlockWords(block: FolderBlock, offer: FolderOffer, i18n: I18n, engine: string): string {
  const need = bytesText(offer.remaining, i18n);
  const free = bytesText(offer.free ?? 0, i18n);
  return i18n.dynamic(FOLDER_BLOCK_KEY[block], { engine, file: offer.file, need, free });
}

/** The words of a refusal of the plan, with the file, the model name or the sizes it is about. */
export function folderRefusalWords(refusal: FolderRefusal, i18n: I18n, engine: string): string {
  const key = FOLDER_REFUSAL_KEY[refusal.kind];
  switch (refusal.kind) {
    case 'revisionMoved':
    case 'noCommit':
      return i18n.dynamic(key, { engine });
    case 'incomplete':
    case 'unverifiable':
    case 'mismatch':
      return i18n.dynamic(key, { engine, file: refusal.file });
    case 'modelUnknown':
    case 'unsafeName':
      return i18n.dynamic(key, { engine, name: refusal.name });
    case 'pathTooLong':
      return i18n.dynamic(key, { chars: refusal.chars, limit: refusal.limit });
    case 'noRoom':
      return i18n.dynamic(key, { need: bytesText(refusal.need, i18n), free: bytesText(refusal.free, i18n) });
  }
}
