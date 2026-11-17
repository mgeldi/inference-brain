// The preview of a model with some edits staged, as the page needs it: the answer that belongs to
// the edits as they are now (an answer that arrives late for older edits is dropped), kept in view
// while the next one is on its way so that the rail does not blink, and refreshed when what the
// preview reads has changed (the catalog row, the model that runs).
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import { IbError } from '../../api';
import type { StagedReader } from '../../api/vision';
import type { I18n } from '../../i18n';
import { useI18n } from '../../i18n/react';
import type { KnobEdit, ProfilePreview } from '../../api/preview';
import { useApi } from '../../app/AppContext';
import { BROWSER_TIMERS, PREVIEW_DEBOUNCE_MS, debounced } from './debounce';

export interface PreviewState {
  readonly preview: ProfilePreview | null;
  /** A preview is being asked for or is on its way. */
  readonly pending: boolean;
  /** The words of the last refusal, or `null` when the last ask was answered. */
  readonly error: string | null;
}

const FIRST: PreviewState = { preview: null, pending: true, error: null };

/** The refusals of a raw argument the product makes itself, by the shell's word (`desktop::raw_refusal`). */
const RAW_REFUSALS = ['raw_listen', 'raw_memory', 'raw_model_file', 'raw_unknown_option', 'raw_unsupported_option', 'raw_removed_option', 'raw_tool_parser_token', 'raw_needs_value', 'raw_invalid_value'] as const;

/**
 * The words of a failed preview: a raw argument the product refuses itself in the page's own
 * language, else the shell's own sentence, empty when it said none. An engine's words are
 * never reworded: they come as the shell's sentence.
 */
export function wordsOfPreviewFailure(failure: unknown, i18n: I18n): string {
  if (failure instanceof IbError && failure.argument !== null) {
    const word = RAW_REFUSALS.find((candidate) => candidate === failure.shell);
    if (word !== undefined) return i18n.t(`modelDetail.rawRefusal.${word}`, { option: failure.argument.option, value: failure.argument.value ?? '' });
  }
  return (failure instanceof IbError || failure instanceof Error ? failure.message : '').trim();
}

export interface UsePreview {
  readonly state: PreviewState;
  /** Asks now for what is waiting for the rest of the debounce (the pointer let go of the slider). */
  readonly flush: () => void;
}

/** What the preview is asked for: the typed edits and the fields that leave the row, the raw arguments when they are being typed, and the picture reader when it is staged. */
interface Wanted {
  readonly edits: readonly KnobEdit[];
  readonly args: readonly string[] | null;
  /** The picture reader the page has staged and not applied: the estimate counts it. */
  readonly reader: StagedReader | null;
  /** Profile fields that leave the row before the edits are applied. */
  readonly unset: readonly string[];
}

/**
 * `edits` staged on `modelKey`. `refreshKey` changes when what the preview reads has changed.
 * `enabled` false asks for nothing and keeps what was answered. `args` are the raw arguments being
 * typed, not saved: a daemon that can preview them (`api.expert`) answers for them, any other
 * answers for the saved row and the page says so. `reader` is the images switch staged and not applied.
 */
export function useProfilePreview(
  modelKey: string,
  edits: readonly KnobEdit[],
  refreshKey: string,
  enabled = true,
  args: readonly string[] | null = null,
  reader: StagedReader | null = null,
  unset: readonly string[] = [],
): UsePreview {
  const api = useApi();
  const i18n = useI18n();
  const [state, setState] = useState<PreviewState>(FIRST);
  const sequence = useRef(0);
  const signature = JSON.stringify([edits, args, reader, unset]);
  const latest = useRef<Wanted>({ edits, args, reader, unset });
  latest.current = { edits, args, reader, unset };

  const ask = useMemo(
    () =>
      debounced<Wanted>(
        (wanted) => {
          sequence.current += 1;
          const mine = sequence.current;
          setState((before) => ({ ...before, pending: true }));
          const staged = wanted.reader ?? undefined;
          const answer =
            wanted.args !== null && api.expert !== undefined
              ? api.expert.previewArgs(modelKey, wanted.edits, wanted.args, staged, wanted.unset)
              : api.preview(modelKey, wanted.edits, staged, wanted.unset);
          answer.then(
            (preview) => {
              if (mine === sequence.current) setState({ preview, pending: false, error: null });
            },
            (failure: unknown) => {
              if (mine === sequence.current) setState((before) => ({ ...before, pending: false, error: wordsOfPreviewFailure(failure, i18n) }));
            },
          );
        },
        PREVIEW_DEBOUNCE_MS,
        BROWSER_TIMERS,
      ),
    [api, modelKey, i18n],
  );

  const empty = edits.length === 0 && args === null && unset.length === 0;
  useEffect(() => {
    if (!enabled) return undefined;
    ask.ask(latest.current);
    // The first look and a look after a refresh need no rest; an edit does, because more are coming.
    if (empty) ask.flush();
    return () => {
      ask.cancel();
    };
  }, [ask, signature, refreshKey, enabled, empty]);

  useEffect(
    () => () => {
      // A page that is left answers nothing: the next answer to arrive is dropped.
      sequence.current += 1;
    },
    [],
  );

  const flush = useCallback(() => {
    ask.flush();
  }, [ask]);
  return { state, flush };
}
