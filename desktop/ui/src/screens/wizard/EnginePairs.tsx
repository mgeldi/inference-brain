// The top of the model step after the person chose an engine: the pairs the library offers for that
// engine on this PC, each with the button that opens the recommendation on it (whose one button sets
// it up), or, when there is none, a plain sentence that says so and points at the picker below. The
// pairs that fit nowhere on this PC come after them (`tooBigOfEngine`), each with what it needs against
// what the PC has, and are set up only after one confirmation; they are never recommended. The lists
// are the library's (`pairsOfEngine`); nothing here judges a pair.
import { useState } from 'react';

import type { Pair, ProductSnapshot } from '../../api';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { Note } from '../../components/ui/Note';
import { useI18n } from '../../i18n/react';
import { backendName } from './engineWords';
import { compactWords, tooBigWords } from './pairWords';
import { pairsOfEngine, tooBigOfEngine } from './pairs';

interface EnginePairsProps {
  readonly product: ProductSnapshot;
  readonly engine: string;
  readonly onSetUp: (id: string) => void;
  /** Takes the model of a pair that is already set up (`already_here`, its catalog key). */
  readonly onChoose: (key: string) => void;
  /**
   * Sets up a pair that fits nowhere on this PC, once the person confirmed it: answers the words of a
   * refusal, or `null` once the setup runs.
   */
  readonly onSetUpAnyway: (pair: Pair) => Promise<string | null>;
}

export function EnginePairs(props: EnginePairsProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const engine = backendName(i18n, props.engine);
  const pairs = pairsOfEngine(props.product, props.engine);
  const tooBig = tooBigOfEngine(props.product, props.engine);
  if (pairs.length === 0 && tooBig.length === 0) {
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
            <PairRow pair={pair} onSetUp={props.onSetUp} onChoose={props.onChoose} />
          </li>
        ))}
        {tooBig.map((pair) => (
          <li key={pair.id}>
            <TooBigRow pair={pair} product={props.product} onSetUpAnyway={props.onSetUpAnyway} />
          </li>
        ))}
      </ul>
    </section>
  );
}

/** One pair: set up by its button, or, when it already is a card here, said so and taken as it is. */
function PairRow({ pair, onSetUp, onChoose }: { readonly pair: Pair; readonly onSetUp: (id: string) => void; readonly onChoose: (key: string) => void }) {
  const i18n = useI18n();
  const { t } = i18n;
  const here = pair.already_here;
  const byHand = here === null && pair.setup.kind !== 'one_button';
  return (
    <Card className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-3 gap-y-1 px-4 py-3" data-pair={pair.id}>
      <b className="font-medium">{pair.label}</b>
      <Button
        className="row-span-2"
        size="sm"
        disabled={byHand}
        onClick={() => {
          if (here === null) onSetUp(pair.id);
          else onChoose(here);
        }}
      >
        {t(here === null ? 'wizard.model.engine.setUp' : 'wizard.model.engine.choose')}
      </Button>
      <span className="text-xs text-fg-3">
        {here !== null ? t('wizard.model.engine.here') : byHand ? t('wizard.recommend.reason.byHand') : compactWords(i18n, pair)}
      </span>
    </Card>
  );
}

/** A pair that fits nowhere on this PC: what it needs, and its setup after one confirmation. */
function TooBigRow({ pair, product, onSetUpAnyway }: { readonly pair: Pair; readonly product: ProductSnapshot; readonly onSetUpAnyway: (pair: Pair) => Promise<string | null> }) {
  const i18n = useI18n();
  const { t } = i18n;
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [refusal, setRefusal] = useState<string | null>(null);
  const confirm = async (): Promise<void> => {
    setBusy(true);
    setRefusal(null);
    const words = await onSetUpAnyway(pair);
    setBusy(false);
    if (words !== null) setRefusal(words);
  };
  return (
    <Card className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-3 gap-y-1 px-4 py-3" data-pair={pair.id} data-too-big>
      <b className="font-medium">{pair.label}</b>
      {asking ? null : (
        <Button
          className="row-span-2"
          size="sm"
          variant="secondary"
          onClick={() => {
            setAsking(true);
          }}
        >
          {t('wizard.model.engine.setUp')}
        </Button>
      )}
      <span className="col-start-1 text-xs text-warn-fg">{tooBigWords(i18n, pair, product.pairs.machine)}</span>
      {asking ? (
        <div role="alert" className="col-span-2 mt-2 grid justify-items-start gap-2">
          <span className="text-xs">{t('wizard.model.engine.tooBig.ask', { model: pair.label })}</span>
          <span className="inline-flex gap-2">
            <Button
              size="sm"
              busy={busy}
              onClick={() => {
                void confirm();
              }}
            >
              {t('wizard.model.engine.tooBig.confirm')}
            </Button>
            <Button
              size="sm"
              variant="secondary"
              disabled={busy}
              onClick={() => {
                setAsking(false);
              }}
            >
              {t('wizard.model.engine.tooBig.cancel')}
            </Button>
          </span>
          {refusal === null || refusal === '' ? null : <span className="text-xs text-bad-fg [overflow-wrap:anywhere]">{refusal}</span>}
        </div>
      ) : null}
    </Card>
  );
}
