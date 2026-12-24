// The page of one listed model: which edition, on which engine, in which version. An engine that
// cannot run here stays in the choice, greyed, with its reason. What the choice leads to (a download,
// the library's setup, an ID for vLLM, a file that is here already) is the one action of the footer.
import { ArrowLeft, ExternalLink } from 'lucide-react';

import type { ProductSnapshot } from '../../../api';
import { OptionCard, OptionGroup } from '../../../components/domain/OptionCard';
import { Button } from '../../../components/ui/Button';
import { InlineEmpty } from '../../../components/ui/EmptyState';
import { Icon } from '../../../components/ui/Icon';
import { Note } from '../../../components/ui/Note';
import { SegmentedControl } from '../../../components/ui/SegmentedControl';
import { Tag } from '../../../components/ui/Tag';
import { useI18n } from '../../../i18n/react';
import { blockedWords } from '../../engines/engineAccess';
import { engineLabel } from '../../engines/words';
import { FolderPage } from '../../huggingface/FolderPage';
import { HubPending } from '../../huggingface/HubView';
import { InlineOffer } from '../../huggingface/Offer';
import { Gated, Licence, NotStarted, SectionTitle } from '../../huggingface/RepoDetail';
import { fileOf, isModelFolder } from '../../huggingface/model';
import { useFocusOnMount } from '../../huggingface/useFocusOnMount';
import { bytesText } from '../../huggingface/words';
import { ChoiceFitLabel } from './FamilyRow';
import { backendsOf, editionsOf, type Choice, type Edition, type Family } from './families';
import { moveTo, wayOf, type ModelBrowser, type Way } from './useModelBrowser';

const NOTES = { setup: 'addModel.setupNote', unplaced: 'engines.catalog.unplaced', reference: 'addModel.referenceNote', existing: 'addModel.existingNote' } as const satisfies Record<Exclude<Way, 'download'>, string>;

interface PartProps {
  readonly family: Family;
  readonly choice: Choice;
  readonly product: ProductSnapshot;
  readonly onChoose: (choice: Choice) => void;
}

function Editions({ family, choice, product, onChoose }: PartProps) {
  const { t } = useI18n();
  const editions = editionsOf(family.choices);
  if (editions.length < 2) return null;
  return (
    <section className="grid gap-2">
      <SectionTitle>{t('addModel.edition')}</SectionTitle>
      <div className="min-w-0 overflow-x-auto">
        <SegmentedControl<Edition>
          // The segments keep the room their words need; a narrow window scrolls them.
          className="w-max"
          label={t('addModel.edition')}
          value={choice.edition}
          options={editions.map((edition) => ({ value: edition, label: edition === 'Original' ? t('addModel.original') : edition }))}
          onValueChange={(edition) => {
            const next = moveTo(family, product, (candidate) => candidate.edition === edition && candidate.backend === choice.backend && candidate.state !== 'blocked')
              ?? moveTo(family, product, (candidate) => candidate.edition === edition);
            if (next !== null) onChoose(next);
          }}
        />
      </div>
    </section>
  );
}

function Engines({ family, choice, product, onChoose }: PartProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const choices = family.choices.filter((candidate) => candidate.edition === choice.edition);
  return (
    <section className="grid gap-2">
      <SectionTitle>{t('addModel.engine')}</SectionTitle>
      <OptionGroup label={t('addModel.engine')} value={choice.backend} className="sm:grid-cols-2"
        onValueChange={(backend) => {
          const next = moveTo(family, product, (candidate) => candidate.edition === choice.edition && candidate.backend === backend);
          if (next !== null) onChoose(next);
        }}>
        {backendsOf(choices).map((backend) => {
          const own = choices.filter((candidate) => candidate.backend === backend);
          const access = own[0]?.access;
          const state = own.some((candidate) => candidate.state === 'ready') ? 'ready' : own.some((candidate) => candidate.state === 'update') ? 'update' : 'install';
          return access?.state === 'blocked'
            ? <OptionCard key={backend} value={backend} title={engineLabel(i18n, backend)} whyNot={`${engineLabel(i18n, backend)} ${blockedWords(i18n, access)}`} />
            : <OptionCard key={backend} value={backend} title={engineLabel(i18n, backend)} aside={t(`addModel.engineState.${state}`)} />;
        })}
      </OptionGroup>
    </section>
  );
}

function Versions({ family, choice, onChoose }: PartProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const choices = family.choices.filter((candidate) => candidate.edition === choice.edition && candidate.backend === choice.backend);
  const repeated = (candidate: Choice): boolean => choices.some((other) => other !== candidate && other.entry.quant === candidate.entry.quant);
  return (
    <section className="grid gap-2">
      <SectionTitle>{t('addModel.version')}</SectionTitle>
      <OptionGroup label={t('addModel.version')} value={choice.id} className="sm:grid-cols-2"
        onValueChange={(id) => {
          const next = choices.find((candidate) => candidate.id === id);
          if (next !== undefined) onChoose(next);
        }}>
        {choices.map((candidate) => (
          <OptionCard
            key={candidate.id}
            value={candidate.id}
            title={candidate.entry.quant}
            aside={candidate.bytes === null ? null : <span className="tabular-nums">{bytesText(candidate.bytes, i18n)}</span>}
            description={(
              <>
                <ChoiceFitLabel choice={candidate} />
                {/* Two repositories can publish the same quant: only then does the row need to say which one it is. */}
                {repeated(candidate) ? <span className="block min-w-0 truncate font-mono text-code text-fg-3">{candidate.entry.target.repo}</span> : null}
              </>
            )}
            tags={candidate.here ? <Tag>{t('hf.files.here')}</Tag> : undefined}
          />
        ))}
      </OptionGroup>
      {choice.entry.target.file === '' ? null : <p className="m-0 font-mono text-code text-fg-3 [overflow-wrap:anywhere]">{choice.entry.target.file}</p>}
    </section>
  );
}

/** What the hub says of the chosen file's repository: its licence, whether it is gated, and the folder's own page. */
function Listing({ browser, choice, offer }: { readonly browser: ModelBrowser; readonly choice: Choice; readonly offer: 'inline' | 'elsewhere' }) {
  const { t } = useI18n();
  const { hf } = browser;
  const { open } = hf;
  const { repo, file } = choice.entry.target;
  if (hf.search.phase !== 'done') return <HubPending hf={hf} />;
  if (open?.repo.toLowerCase() !== repo.toLowerCase()) {
    // The lookup of a choice just made has not begun, or the hub does not have the repository.
    return hf.lookup?.repo === repo ? <InlineEmpty>{t('hf.catalogUnavailable', { file })}</InlineEmpty> : null;
  }
  const notice = <NotStarted hf={hf} />;
  return (
    <>
      <Licence repo={open} />
      {open.gated ? <Gated hf={hf} /> : null}
      {isModelFolder(open) ? <FolderPage repo={open} hf={hf} pinned={offer === 'elsewhere'} notice={hf.startWords === null ? null : notice} /> : (
        <>
          {fileOf(open, file) === null ? <InlineEmpty>{t('hf.catalogUnavailable', { file })}</InlineEmpty> : null}
          <Button className="w-fit" size="sm" onClick={browser.openRepository}>{t('addModel.allFiles')}</Button>
          {notice}
          {offer === 'inline' ? <InlineOffer hf={hf} /> : null}
        </>
      )}
    </>
  );
}

interface FamilyDetailProps {
  readonly browser: ModelBrowser;
  readonly family: Family;
  readonly choice: Choice;
  readonly product: ProductSnapshot;
  readonly offer: 'inline' | 'elsewhere';
}

export function FamilyDetail({ browser, family, choice, product, offer }: FamilyDetailProps) {
  const { t } = useI18n();
  const heading = useFocusOnMount<HTMLHeadingElement>();
  const way = wayOf(choice, browser.local);
  const parts = { family, choice, product, onChoose: browser.choose };
  return (
    <div className="grid min-w-0 content-start gap-5">
      <div>
        <Button variant="ghost" size="sm" icon={ArrowLeft} onClick={browser.closeFamily} className="-ml-2.5">{t('addModel.back')}</Button>
      </div>
      <header className="grid gap-1">
        <h3 ref={heading} tabIndex={-1} className="m-0 text-lg font-semibold outline-none [overflow-wrap:anywhere]">{family.name}</h3>
        <a className="inline-flex w-fit items-center gap-1 rounded-sm font-mono text-code text-fg-3 [overflow-wrap:anywhere] hover:text-fg hover:underline" href={choice.entry.source} rel="noopener noreferrer">
          {choice.entry.target.repo}<Icon icon={ExternalLink} size={12} />
        </a>
      </header>
      <Editions {...parts} />
      <Engines {...parts} />
      <Versions {...parts} />
      {way === 'download' ? <Listing browser={browser} choice={choice} offer={offer} /> : <Note>{t(NOTES[way])}</Note>}
    </div>
  );
}
