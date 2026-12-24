// One listed model in "Add a model": its name, the editions it comes in, the engines that run it
// here, and whether the version it stands for fits, with that version and its size. The whole row is
// one button that opens the model.
import { useEffect, useRef } from 'react';

import { FitLabel, type FitTone } from '../../../components/state/FitLabel';
import { Tag } from '../../../components/ui/Tag';
import { useI18n } from '../../../i18n/react';
import type { I18n } from '../../../i18n';
import { MIDDLE_DOT, SPACE } from '../../../lib/symbols';
import { engineLabel } from '../../engines/words';
import { OPEN_BUTTON } from '../../huggingface/Results';
import { bytesText } from '../../huggingface/words';
import { backendsOf, editionsOf, type Choice, type ChoiceFit, type FamilyRow as Row } from './families';

const TONE: Readonly<Record<NonNullable<ChoiceFit>, FitTone>> = { card: 'good', memory: 'half', none: 'no' };

/** The verdict by size, nothing where no size is known. */
export function ChoiceFitLabel({ choice }: { readonly choice: Choice }) {
  const { t } = useI18n();
  if (choice.fit === null) return null;
  return <FitLabel tone={TONE[choice.fit]} label={t(`addModel.fit.${choice.fit}`)} detail={t('addModel.fitCheck')} className="flex-none" />;
}

/** "UD-Q4_K_XL · 21 GB" */
function versionText(choice: Choice, i18n: I18n): string {
  return [choice.entry.quant, ...(choice.bytes === null ? [] : [bytesText(choice.bytes, i18n)])].join(`${SPACE}${MIDDLE_DOT}${SPACE}`);
}

interface FamilyRowProps {
  readonly row: Row;
  /** The row the person came back from: it takes the focus once, as the list is drawn. */
  readonly focusMe: boolean;
  readonly onOpen: () => void;
}

export function FamilyRow({ row, focusMe, onOpen }: FamilyRowProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const { family, shown, choices, recommended } = row;
  const button = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (focusMe) button.current?.focus();
    // Once, when the list is drawn: a later change of the row must not take the focus again.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const editions = editionsOf(choices).filter((edition) => edition !== 'Original');
  return (
    <li className="relative grid min-w-0 gap-1 px-4 py-2.5 transition-colors duration-(--ib-duration-fast) hover:bg-hover">
      <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
        <h4 className="m-0 min-w-0 text-md leading-5 font-medium">
          <button ref={button} type="button" data-ib-row="" className={OPEN_BUTTON} onClick={onOpen}>
            {family.name}
          </button>
        </h4>
        {recommended ? <Tag strong>{t('addModel.recommended')}</Tag> : null}
        {shown.here ? <Tag>{t('hf.files.here')}</Tag> : null}
        {editions.map((edition) => <Tag key={edition}>{edition}</Tag>)}
      </div>
      <div className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1 text-xs text-fg-3">
        <span className="min-w-0 flex-1 basis-40">{backendsOf(choices).map((backend) => engineLabel(i18n, backend)).join(`${SPACE}${MIDDLE_DOT}${SPACE}`)}</span>
        <ChoiceFitLabel choice={shown} />
        <span className="min-w-0 truncate text-fg-2 tabular-nums sm:min-w-44 sm:text-right">{versionText(shown, i18n)}</span>
      </div>
    </li>
  );
}
