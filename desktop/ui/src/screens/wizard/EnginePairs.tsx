// The top of the model step after the person chose an engine: the pairs the library offers for that
// engine on this PC, each with the button that opens the recommendation on it (whose one button sets
// it up), or, when there is none, a plain sentence that says so and points at the picker below. The
// list is the library's (`pairsOfEngine`); nothing here judges a pair.
import type { Pair, ProductSnapshot } from '../../api';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { Note } from '../../components/ui/Note';
import { useI18n } from '../../i18n/react';
import { backendName } from './engineWords';
import { compactWords } from './pairWords';
import { pairsOfEngine } from './pairs';

export function EnginePairs(props: { readonly product: ProductSnapshot; readonly engine: string; readonly onSetUp: (id: string) => void }) {
  const i18n = useI18n();
  const { t } = i18n;
  const engine = backendName(i18n, props.engine);
  const pairs = pairsOfEngine(props.product, props.engine);
  if (pairs.length === 0) {
    return (
      <Note className="mb-4" lead={t('wizard.model.engine.noneTitle', { engine })}>
        {t('wizard.model.engine.none', { engine })}
      </Note>
    );
  }
  return (
    <section className="mb-6" aria-label={t('wizard.model.engine.title', { engine })}>
      <h2 className="m-0 mb-2 text-md font-semibold">{t('wizard.model.engine.title', { engine })}</h2>
      <ul className="m-0 grid list-none gap-2 p-0">
        {pairs.map((pair) => (
          <li key={pair.id}>
            <PairRow pair={pair} onSetUp={props.onSetUp} />
          </li>
        ))}
      </ul>
    </section>
  );
}

function PairRow({ pair, onSetUp }: { readonly pair: Pair; readonly onSetUp: (id: string) => void }) {
  const i18n = useI18n();
  const { t } = i18n;
  const byHand = pair.setup.kind !== 'one_button';
  return (
    <Card className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-3 gap-y-1 px-4 py-3" data-pair={pair.id}>
      <b className="font-medium">{pair.label}</b>
      <Button
        className="row-span-2"
        size="sm"
        disabled={byHand}
        onClick={() => {
          onSetUp(pair.id);
        }}
      >
        {t('wizard.model.engine.setUp')}
      </Button>
      <span className="text-xs text-fg-3">{byHand ? t('wizard.recommend.reason.byHand') : compactWords(i18n, pair)}</span>
    </Card>
  );
}
