// The exact memory size of the Expert view: a number field for a size the stops of the Memory slider
// do not have (the row that holds it is `expert/MemoryRow.tsx`: the Expert view adds below the Simple
// card and never moves it). What is typed is taken over as the page's memory when the field is left,
// on Enter, or after a short pause (the slider follows, and the estimate is asked for as for any
// stop); a draft that is not a number the page accepts says why under the field and holds the apply
// back. The logic is `exact.ts` and the hook's; this draws.
import { useEffect, useId, useRef } from 'react';

import { FieldMessage, Input } from '../../components/ui/Field';
import { useI18n } from '../../i18n/react';
import type { ExactEntry } from './exact';
import type { ModelDetail } from './useModelDetail';

/** How long a valid draft rests before it is taken over, in milliseconds. */
export const SETTLE_MS = 600;

type Problem = NonNullable<ExactEntry['problem']>;

/** The sentence for a draft that is not a size, or `null` for an empty field (nothing is wrong yet, a number is still to come). */
function problemWords(t: ReturnType<typeof useI18n>['t'], format: ReturnType<typeof useI18n>['format'], problem: Problem, known: boolean): string | null {
  switch (problem.kind) {
    case 'empty':
      return null;
    case 'whole':
      return t('modelDetail.exact.whole');
    case 'zero':
      return t('modelDetail.exact.zero');
    case 'above':
      return t(known ? 'modelDetail.exact.above' : 'modelDetail.exact.aboveCatalog', { max: format.number(problem.max) });
  }
}

export function ExactSize({ detail, disabled }: { readonly detail: ModelDetail; readonly disabled: boolean }) {
  const { t, format } = useI18n();
  const { exact } = detail;
  const id = useId();
  const hintId = `${id}-hint`;
  const messageId = `${id}-message`;
  const settle = useRef(detail.settleContext);
  settle.current = detail.settleContext;
  // A draft that is a number rests a moment and is taken over; typing again starts the rest anew.
  useEffect(() => {
    if (exact.pending === null) return undefined;
    const handle = window.setTimeout(() => {
      settle.current();
    }, SETTLE_MS);
    return () => {
      window.clearTimeout(handle);
    };
  }, [exact.pending, exact.text]);
  const message = exact.problem === null ? null : problemWords(t, format, exact.problem, exact.known);
  return (
    <div className="grid gap-1.5">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
        <label htmlFor={id} className="text-fg-2">
          {t('modelDetail.exact.label')}
        </label>
        <Input
          id={id}
          numeric
          inputMode="numeric"
          autoComplete="off"
          spellCheck={false}
          className="w-36 text-right"
          value={exact.text}
          disabled={disabled}
          aria-invalid={message === null ? undefined : true}
          aria-describedby={message === null ? hintId : `${hintId} ${messageId}`}
          onChange={(event) => {
            detail.typeContext(event.target.value);
          }}
          onBlur={detail.settleContext}
          onKeyDown={(event) => {
            if (event.key !== 'Enter') return;
            event.preventDefault();
            detail.settleContext();
          }}
        />
        <span id={hintId} className="text-xs text-fg-3">
          {exact.known ? t('modelDetail.exact.hintMax', { max: format.number(exact.max) }) : t('modelDetail.exact.hint')}
        </span>
      </div>
      {message === null ? null : (
        <FieldMessage id={messageId} tone="error">
          {message}
        </FieldMessage>
      )}
    </div>
  );
}
