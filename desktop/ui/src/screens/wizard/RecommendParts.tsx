// The parts of the recommendation step around the list of pairs: the choice of purpose, the pair that
// is set up by hand, the verdict when nothing fits, and the notes under the list.
import { Lock } from 'lucide-react';

import type { Pair, PairMachine, ProductSnapshot, PurposeList } from '../../api';
import type { PurposeId } from '../../api/pairs';
import { StateGlyph } from '../../components/state/StateGlyph';
import { Verdict } from '../../components/state/Verdict';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { Icon } from '../../components/ui/Icon';
import { Note } from '../../components/ui/Note';
import { SegmentedControl } from '../../components/ui/SegmentedControl';
import { Tag } from '../../components/ui/Tag';
import { useI18n } from '../../i18n/react';
import { MIDDLE_DOT } from '../../lib/symbols';
import { gbText } from '../models/words';
import { pcFactsOf } from './pc';
import { PURPOSE_ORDER } from './pairs';
import { basisWords, leftOutWords, manualName, manualWords, nothingWords, roleWords } from './pairWords';

/** This PC in one line, above the recommendation; "PC details" leads back to the first step. Hidden in a low window. */
export function PcLine({ product, onDetails }: { readonly product: ProductSnapshot; readonly onDetails: () => void }) {
  const i18n = useI18n();
  const { t } = i18n;
  const pc = pcFactsOf(product.hardware);
  const card = pc.gpu === null ? t('wizard.recommend.pc.noCard') : pc.gpu.gb === null ? pc.gpu.name : `${pc.gpu.name} ${MIDDLE_DOT} ${gbText(i18n, pc.gpu.gb)}`;
  const value = pc.ramGb === null ? card : `${card} ${MIDDLE_DOT} ${t('wizard.recommend.pc.ram', { ram: gbText(i18n, pc.ramGb) })}`;
  return (
    <div data-pc-line className="mb-4 flex flex-wrap items-center gap-x-3 gap-y-1 rounded-lg border border-line bg-surface px-3 py-2 text-sm [@media(max-height:600px)]:hidden">
      <StateGlyph name={pc.gpu === null ? 'half' : 'ready'} />
      <span className="text-fg-2">{t('wizard.recommend.pc.label')}</span>
      <span className="min-w-0 text-fg [overflow-wrap:anywhere]">{value}</span>
      <Button variant="ghost" size="sm" className="ml-auto" onClick={onDetails}>
        {t('wizard.recommend.pc.details')}
      </Button>
    </div>
  );
}

/** "Mostly for" and the two purposes: component state only, nothing stores it. */
export function Purposes({ value, onChange }: { readonly value: PurposeId; readonly onChange: (purpose: PurposeId) => void }) {
  const { t } = useI18n();
  return (
    <div className="mb-4 flex flex-wrap items-center gap-3">
      <span className="text-fg-2">{t('wizard.recommend.purpose.label')}</span>
      <SegmentedControl<PurposeId>
        label={t('wizard.recommend.purpose.label')}
        size="sm"
        value={value}
        options={PURPOSE_ORDER.map((purpose) => ({ value: purpose, label: t(`wizard.recommend.purpose.${purpose}`) }))}
        onValueChange={onChange}
      />
    </div>
  );
}

/** The pairs that need setting up by hand: listed, not judged, with no button. */
export function ByHand({ pairs }: { readonly pairs: readonly Pair[] }) {
  const i18n = useI18n();
  if (pairs.length === 0) return null;
  return (
    <section className="mt-6" aria-label={i18n.t('wizard.recommend.manual.title')}>
      <h2 className="m-0 mb-2 text-md font-semibold">{i18n.t('wizard.recommend.manual.title')}</h2>
      <div className="grid gap-2">
        {pairs.map((pair) => (
          <Card key={pair.id} className="grid grid-cols-[16px_minmax(0,1fr)_auto] items-start gap-x-3 gap-y-0.5 px-4 py-3.5" data-manual={pair.id}>
            <Icon icon={Lock} className="mt-0.5 text-fg-3" />
            <b className="min-w-0 font-medium text-md [overflow-wrap:anywhere]">{manualName(i18n, pair)}</b>
            <Tag>{roleWords(i18n, { role: 'manual_setup' })}</Tag>
            <span className="col-start-2 col-end-4 text-xs leading-[18px] text-fg-2">{manualWords(i18n, pair)}</span>
          </Card>
        ))}
      </div>
    </section>
  );
}

/**
 * Nothing on the list fits: the verdict, the cause with its figures under it (left-aligned, as a sentence
 * is read), and the way on. The pairs set aside are not counted again.
 */
export function NothingFits({ list }: { readonly list: PurposeList }) {
  const i18n = useI18n();
  const words = nothingWords(i18n, list.nothing);
  return (
    <>
      <Verdict state="half" statement={i18n.t('wizard.recommend.nothing.title')} />
      {words === null ? null : <p className="m-0 mt-3 text-fg-2" data-note="cause">{words}</p>}
      <Note className="mt-3">{i18n.t('wizard.recommend.nothing.next')}</Note>
    </>
  );
}

/** What the order rests on, and the pairs that were set aside. */
export function Notes({ list, basis, machine }: { readonly list: PurposeList; readonly basis: 'estimated' | 'measured' | 'unknown'; readonly machine: PairMachine | null }) {
  const i18n = useI18n();
  return (
    <div className="mt-4 grid gap-1.5">
      <div data-note="basis">
        <Note>{basisWords(i18n, basis)}</Note>
      </div>
      {leftOutWords(i18n, list, machine).map((line) => (
        <div key={line} data-note="left-out">
          <Note>{line}</Note>
        </div>
      ))}
    </div>
  );
}
