// One pair of the recommendation step: a card of the radio group. The chosen card shows what the
// library worked out for it as a short list of facts, each in words, and the bar that places it in
// the memory it runs in; a card that is not chosen shows one line. Nothing in a card is a number the
// person cannot trace to one of those facts, and no interactive element sits inside it.
import { useId } from 'react';
import type { Pair, PairMachine } from '../../api';
import { OptionCard } from '../../components/domain/OptionCard';
import { FitBar } from '../../components/domain/FitBar';
import { Note } from '../../components/ui/Note';
import { Tag } from '../../components/ui/Tag';
import type { I18n, MessageKey } from '../../i18n';
import { useI18n } from '../../i18n/react';
import { MIDDLE_DOT } from '../../lib/symbols';
import { barOf } from './pairs';
import {
  cautionWords,
  compactWords,
  downloadWords,
  engineWords,
  groundWords,
  imagesWords,
  leadWords,
  licenceWords,
  memoryWords,
  qualityWords,
  roleWords,
  runsOnWords,
  speedWords,
} from './pairWords';

interface Fact {
  readonly key: string;
  readonly label: string;
  readonly value: string;
}

function Facts({ facts }: { readonly facts: readonly Fact[] }) {
  return (
    <span className="grid grid-cols-[minmax(112px,max-content)_minmax(0,1fr)] gap-x-4 gap-y-1 [@media(max-height:600px)]:grid-cols-[max-content_minmax(0,1fr)_max-content_minmax(0,1fr)]">
      {facts.map((fact) => (
        <span key={fact.key} className="contents" data-fact={fact.key}>
          <span className="text-fg-2">{fact.label}</span>
          <span className="min-w-0 text-fg [overflow-wrap:anywhere]">{fact.value}</span>
        </span>
      ))}
    </span>
  );
}

/** The facts of a chosen pair, in the order of the design: the ones the library did not say are left out. */
function factsOf(args: {
  readonly pair: Pair;
  /** The plan of the engine uses the processor although a card was read: said beside the engine. */
  readonly cpuBuild: string | null;
  readonly i18n: I18n;
}): readonly Fact[] {
  const { pair, cpuBuild, i18n } = args;
  const engine = engineWords(i18n, pair);
  const asked: readonly (readonly [string, MessageKey, string | null])[] = [
    ['answers', 'wizard.recommend.fact.answers', qualityWords(i18n, pair)],
    ['speed', 'wizard.recommend.fact.speed', speedWords(i18n, pair.speed, false, pair.basis)],
    ['basis', 'wizard.recommend.fact.basis', groundWords(i18n, pair)],
    ['memory', 'wizard.recommend.fact.memory', memoryWords(i18n, pair.placement)],
    ['download', 'wizard.recommend.fact.download', downloadWords(i18n, pair)],
    ['images', 'wizard.recommend.fact.images', imagesWords(i18n, pair)],
    ['engine', 'wizard.recommend.fact.engine', cpuBuild === null ? engine : `${engine} ${MIDDLE_DOT} ${cpuBuild}`],
    ['licence', 'wizard.recommend.fact.licence', pair.licence === '' ? null : licenceWords(i18n, pair.licence)],
  ];
  return asked.flatMap(([key, label, value]) => (value === null ? [] : [{ key, label: i18n.dynamic(label), value }]));
}

/** The chosen card: the repository, the sentence that says why (the top only), the bar with its words, then the facts. */
function Chosen(props: { readonly pair: Pair; readonly machine: PairMachine | null; readonly top: boolean; readonly cpuBuild: string | null }) {
  const i18n = useI18n();
  const { pair, machine } = props;
  const bar = barOf(pair.placement, machine);
  const label = runsOnWords(i18n, pair.placement, machine);
  const why = props.top ? leadWords(i18n, pair) : null;
  return (
    <span className="grid gap-2.5 [@media(max-height:600px)]:gap-1.5">
      <span className="text-fg-2 [overflow-wrap:anywhere]">
        {pair.repo} {MIDDLE_DOT} {pair.quant}
      </span>
      {why === null ? null : (
        <span data-fact="why" className="text-sm text-fg">
          {why}
        </span>
      )}
      {bar === null || label === null ? null : (
        <span className="grid gap-1">
          <FitBar gpuGb={bar.gpuGb} ramGb={bar.ramGb} scaleGb={bar.scaleGb} markGb={bar.markGb} label={label} />
          <span data-fact="runsOn" className="text-xs text-fg-2">
            {label}
          </span>
          {pair.placement?.low_ram === true ? (
            <span data-fact="lowRam" className="text-xs text-fg-2">
              {i18n.t('wizard.recommend.runsOn.lowRam')}
            </span>
          ) : null}
        </span>
      )}
      <Facts facts={factsOf({ ...props, i18n })} />
    </span>
  );
}

/**
 * A pair as a card of the radio group. `chosen` expands it; `top` adds the sentence that says why it
 * is first; `cpuBuild` is the caution that the engine would run on the processor of a PC with a card.
 */
export function PairCard(props: {
  readonly pair: Pair;
  readonly machine: PairMachine | null;
  readonly chosen: boolean;
  readonly top: boolean;
  readonly cpuBuild?: string | null;
}) {
  const i18n = useI18n();
  const { pair, machine, chosen, top, cpuBuild = null } = props;
  // Only the top of the whole list is "Recommended": another engine's pick shows no tag of that name.
  const role = pair.role === 'recommended' && !top ? null : roleWords(i18n, pair);
  // Only the chosen, expanded card warns: a folded card shows its one line and nothing beside it.
  const cautions = chosen ? cautionWords(i18n, pair) : [];
  const cautionId = useId();
  const card = (
    <OptionCard
      value={pair.id}
      density="roomy"
      title={pair.label}
      aside={
        role === null ? undefined : (
          <Tag data-role={pair.role} strong={pair.role === 'recommended'} className={chosen && pair.role !== 'recommended' ? 'border-line-hover!' : undefined}>
            {role}
          </Tag>
        )
      }
      description={chosen ? <Chosen pair={pair} machine={machine} top={top} cpuBuild={cpuBuild} /> : compactWords(i18n, pair)}
      tags={pair.vision?.on === true ? <Tag data-tag="images">{i18n.t('models.tag.vision')}</Tag> : undefined}
      describedBy={cautions.length === 0 ? undefined : cautionId}
    />
  );
  if (cautions.length === 0) return card;
  // Beside the card, not in it: the card is one radio, and a notice inside would become part of its
  // name. The card names the notices as its description, so a screen reader still reads them with it.
  return (
    <div className="grid gap-1.5">
      {card}
      <div id={cautionId} className="grid gap-1.5">
        {cautions.map((words) => (
          <div key={words} role="status" data-caution="commit_tight" className="ml-[26px]">
            <Note tone="warn" lead={i18n.t('wizard.recommend.caution.lead')}>
              {words} {i18n.t('wizard.recommend.caution.help')}
            </Note>
          </div>
        ))}
      </div>
    </div>
  );
}
