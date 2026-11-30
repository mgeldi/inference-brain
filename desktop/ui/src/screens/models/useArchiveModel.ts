// "Archive…" on a row: which row the dialog is about, the archive, and the three ways back from an
// archived card. Every one of them is a job of the product service: its end decides whether the
// dialog closes — the toast says what was deleted, what stayed and why — or stays open with the
// service's own reason. An archived card has no dialog: "Download again", "Choose file…" and
// "Delete card" are one click each, and each ends in a toast, because a refusal of the service is the
// only word the person gets.
import { useCallback, useState } from 'react';

import { ArchiveResultSchema } from '../../api/archive';
import { useApi, useStore } from '../../app/AppContext';
import { fallbackName, shownKey } from '../../lib/defaultModel';
import { useI18n } from '../../i18n/react';
import type { ArchiveSource, ProductSnapshot } from '../../api';
import { pickKindFor } from './addModel';
import { archiveAction, downloadSource, gateOf, originOf, setFileAction, sourceOfRecorded, unarchiveAction, type ArchiveGate } from './archive';
import { useRunAction, type Outcome } from './jobs';
import type { ModelItem } from './items';
import { menuButtonOf } from './ModelMenu';

/** What the dialog confirms: the row, and the origin to write (none when nothing was confirmed). */
export interface ArchiveAsk {
  readonly item: ModelItem;
  readonly source: ArchiveSource | null;
}

export interface ArchiveModel {
  /** The row whose archive dialog is open. */
  readonly asking: ModelItem | null;
  /** Whether the row's entry may be chosen, and the reason when it may not. */
  readonly gate: (item: ModelItem) => ArchiveGate;
  readonly ask: (item: ModelItem) => void;
  readonly close: () => void;
  /** The dialog's confirm: the archive, and how it ended. */
  readonly archive: (ask: ArchiveAsk) => Promise<Outcome>;
  /** "Download again": the recorded source through the hub's download job, then the unarchive. */
  readonly downloadAgain: (item: ModelItem) => Promise<void>;
  /** "Choose file…": the file pick, the saved `file`, then the unarchive. */
  readonly chooseFile: (item: ModelItem) => Promise<void>;
  /** Where the focus goes when the dialog of row `key` closes: the row's menu, else the page. */
  readonly restoreFocus: (key: string) => (event: Event) => void;
}

/**
 * The archive of the Models screen, the model page and the diagnostics: the dialog's state, the three
 * actions of an archived card, and the gate every entry reads. `fallback` is asked when an entry is
 * drawn, from the screen that holds the snapshot, so the hook keeps no copy of the catalog.
 */
export function useArchiveModel(fallback: () => string | null): ArchiveModel {
  const api = useApi();
  const store = useStore();
  const i18n = useI18n();
  const run = useRunAction();
  const [asking, setAsking] = useState<ModelItem | null>(null);

  const gate = useCallback((item: ModelItem): ArchiveGate => gateOf(item, fallback()), [fallback]);
  const ask = useCallback((item: ModelItem): void => {
    setAsking(item);
  }, []);
  const close = useCallback((): void => {
    setAsking(null);
  }, []);

  const archive = useCallback(
    async ({ item, source }: ArchiveAsk): Promise<Outcome> => {
      const outcome = await run(archiveAction(item.key, source));
      if (outcome.ok) {
        // The service's result says what went: `freed_bytes`, and what it kept for another card.
        const freed = ArchiveResultSchema.safeParse(outcome.result);
        const bytes = freed.success ? freed.data.freed_bytes : null;
        store.dispatch({
          kind: 'toast',
          toast: {
            kind: 'good',
            title: 'models.archive.done',
            values: bytes === null ? { model: item.name } : { model: item.name, size: i18n.format.bytes(bytes) },
            description: bytes !== null && bytes > 0 ? 'models.archive.doneFreed' : 'models.archive.doneNothing',
          },
        });
      }
      return outcome;
    },
    [run, store, i18n],
  );

  const unarchive = useCallback(
    async (item: ModelItem, file: string | null): Promise<void> => {
      const outcome =
        file === null
          ? await run(unarchiveAction(item.key))
          : await run(setFileAction(item.key, file)).then((saved) => (saved.ok ? run(unarchiveAction(item.key)) : saved));
      if (!outcome.ok) {
        store.dispatch({
          kind: 'toast',
          toast: {
            kind: 'bad',
            title: 'models.archived.failed',
            description: outcome.words === '' ? 'models.archived.failedNone' : 'models.refused.reason',
            values: { reason: outcome.words },
          },
        });
        return;
      }
      store.dispatch({
        kind: 'toast',
        toast: {
          kind: 'good',
          title: 'models.archived.back',
          values: { model: item.name, ...(file === null ? {} : { file }) },
          ...(file === null ? {} : { description: 'models.archived.backFile' as const }),
        },
      });
    },
    [run, store],
  );

  const downloadAgain = useCallback(
    async (item: ModelItem): Promise<void> => {
      const origin = originOf(item);
      if (origin.kind !== 'recorded') return;
      const wanted = downloadSource(origin.source);
      if (wanted === null) return;
      const downloaded = await run({ action: 'download_model', repo: wanted.repo, file: wanted.file, expected_sha256: wanted.sha256 ?? '' });
      if (!downloaded.ok) {
        store.dispatch({
          kind: 'toast',
          toast: {
            kind: 'bad',
            title: 'models.archived.downloadFailed',
            description: downloaded.words === '' ? 'models.archived.downloadFailedNone' : 'models.refused.reason',
            values: { reason: downloaded.words },
          },
        });
        return;
      }
      await unarchive(item, null);
    },
    [run, store, unarchive],
  );

  const chooseFile = useCallback(
    async (item: ModelItem): Promise<void> => {
      // A folder engine's card is given back a folder, never a file it cannot read.
      const kind = pickKindFor(store.getState().product?.support ?? [], item.row.backend_kind, item.row.file);
      const file = await api.pickPath(kind).catch(() => null);
      if (file === null) {
        store.dispatch({ kind: 'toast', toast: { kind: 'neutral', title: 'models.archived.noFile' } });
        return;
      }
      await unarchive(item, file);
    },
    [api, store, unarchive],
  );

  const restoreFocus = useCallback((key: string) => {
    return (event: Event): void => {
      event.preventDefault();
      (menuButtonOf(key) ?? document.querySelector<HTMLElement>('main button'))?.focus();
    };
  }, []);

  return { asking, gate, ask, close, archive, downloadAgain, chooseFile, restoreFocus };
}

/**
 * The origin the dialog writes: the card's recorded source stays as it is; a repository found in the
 * hint is written only when the person confirmed it, and then as the repository alone (the dialog
 * knows no revision, no file list and no digest of it, and the loader wants digests to match files).
 * Nothing is written when the card names no origin at all.
 */
export function sourceToWrite(item: ModelItem, confirmed: boolean): ArchiveSource | null {
  const origin = originOf(item);
  if (origin.kind === 'recorded') return sourceOfRecorded(origin.source);
  if (origin.kind === 'proposed' && confirmed) return { repo: origin.repo, revision: null, files: [], sha256: [] };
  return null;
}

/** The fallback model's key, read the way the Models screen reads the default. */
export function fallbackKeyOf(product: ProductSnapshot | null, rows: readonly { readonly key: string; readonly alias?: string | null }[]): string | null {
  return shownKey(fallbackName(product?.catalog.settings ?? null), rows);
}
