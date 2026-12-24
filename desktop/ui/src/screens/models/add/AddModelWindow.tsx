// "Add a model": one large window with one search over the listed models and Hugging Face, the page
// of the model that was chosen, and the form for a file that is on this PC already. The state of a
// download outlives the window: closing it stops nothing, and opening it again finds the download.
// From an engine's own model list the window opens on the one file or ID that was chosen there.
import { useEffect, useRef, useState, type RefObject } from 'react';
import { useNavigate } from 'react-router';

import { useAppState, useStore } from '../../../app/AppContext';
import { modelPath, WIZARD } from '../../../app/routes';
import { Button } from '../../../components/ui/Button';
import { Dialog, DialogWindow, DialogWindowBody } from '../../../components/ui/Dialog';
import { SheetFooter } from '../../../components/ui/Sheet';
import { useI18n } from '../../../i18n/react';
import { HubPage } from '../../huggingface/HubView';
import { OfferButton, OfferSummary } from '../../huggingface/Offer';
import type { Target } from '../../huggingface/useHuggingFace';
import { BrowseList } from './BrowseList';
import { FamilyDetail } from './FamilyDetail';
import { LocalModelForm, type LocalStart } from './LocalModelForm';
import { onHubPage, useModelBrowser, wayOf, type ModelBrowser } from './useModelBrowser';

/** A way to open the window on a repository's file, or on the form (`local`). */
export type WindowStart = { readonly target: Target } | { readonly local: LocalStart };

interface AddModelWindowProps {
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  readonly taken: ReadonlySet<string>;
  /** What had the focus when the window opened: it gets it back when the window closes. */
  readonly opener: RefObject<HTMLElement | null>;
  /** Where to open; `null` opens on the list. */
  readonly start?: WindowStart | null;
  /** The engine whose model list opened the window: it then holds the one entry of `start`, without the list. */
  readonly backend?: string;
}

interface ContentProps {
  readonly browser: ModelBrowser;
  readonly fixed: Target | null;
  readonly onLocal: (start: LocalStart) => void;
  readonly onLeave: () => void;
}

/** The one action of the page that is open, in the footer. */
function Action({ browser, fixed, onLocal, onLeave }: ContentProps) {
  const { t } = useI18n();
  const navigate = useNavigate();
  const { hf, choice } = browser;
  const close = <Button onClick={onLeave}>{t('models.addSheet.close')}</Button>;
  const way = choice === null || hf.run !== null ? null : wayOf(choice, true);
  if (choice !== null && way !== null && way !== 'download') {
    const { target } = choice.entry;
    return (
      <SheetFooter>
        {close}
        {way === 'reference' ? (
          <Button variant="primary" disabled={!browser.references} onClick={() => { onLocal({ vllmModel: target.repo }); }}>{t('models.addSheet.submit')}</Button>
        ) : way === 'existing' ? (
          <Button variant="primary" disabled={choice.state !== 'ready'} onClick={() => { onLocal({ target, ...(choice.existing === null ? {} : { path: choice.existing }) }); }}>{t('hf.addExistingFile')}</Button>
        ) : (
          <Button variant="primary" disabled={way === 'unplaced'} onClick={() => { void navigate(WIZARD.path, { state: { step: 'recommend', pair: choice.pair?.id } }); }}>{t('engines.catalog.setup')}</Button>
        )}
      </SheetFooter>
    );
  }
  const wanted = choice?.entry.target ?? fixed;
  const offered = hf.open !== null && hf.run === null && (wanted === null || wanted.repo.toLowerCase() === hf.open.repo.toLowerCase());
  return offered ? (
    <SheetFooter summary={<OfferSummary hf={hf} id="hf-offer" />}>
      {close}
      <OfferButton hf={hf} describedBy="hf-offer" />
    </SheetFooter>
  ) : <SheetFooter>{close}</SheetFooter>;
}

function Content(props: ContentProps & { readonly all: boolean; readonly onShowAll: () => void; readonly first: boolean }) {
  const { browser, fixed, onLocal, onLeave, all, onShowAll, first } = props;
  const product = useAppState((state) => state.product);
  const { hf, family, choice } = browser;
  return (
    <>
      <DialogWindowBody>
        {product === null ? null
          : family !== null && choice !== null && hf.run === null ? <FamilyDetail browser={browser} family={family} choice={choice} product={product} offer="elsewhere" />
            : fixed !== null || onHubPage(hf) ? <HubPage hf={hf} onDone={onLeave} offer="elsewhere" catalogTarget={fixed} onBack={fixed === null ? hf.closeRepo : undefined} />
              : <BrowseList browser={browser} product={product} focus={first} all={all} onShowAll={onShowAll} onLocal={() => { onLocal({}); }} onReference={(vllmModel) => { onLocal({ vllmModel }); }} />}
      </DialogWindowBody>
      <Action browser={browser} fixed={fixed} onLocal={onLocal} onLeave={onLeave} />
    </>
  );
}

export function AddModelWindow({ open, onOpenChange, taken, opener, start = null, backend }: AddModelWindowProps) {
  const { t } = useI18n();
  const store = useStore();
  const navigate = useNavigate();
  const target = start !== null && 'target' in start ? start.target : null;
  const fixed = backend === undefined ? null : target;
  const [local, setLocal] = useState<LocalStart | null>(null);
  const [all, setAll] = useState(false);
  /** The list is drawn for the first time since the window opened: its field takes the focus. */
  const [first, setFirst] = useState(true);
  const opened = useRef(open);
  opened.current = open;
  // A verified download is a model of the catalog, and the person is taken to it (F9): the window
  // says so in place, and leaving it opens that model's page. A window that was closed meanwhile
  // gets the toast the other way of adding a model has, and the toast offers "Open".
  const added = useRef<string | null>(null);
  const browser = useModelBrowser({
    visible: open,
    engine: backend ?? null,
    catalogTarget: fixed,
    followExisting: backend === undefined,
    onPath: (path) => { setLocal({ path }); },
    onAdded: ({ key, name }) => {
      if (opened.current) added.current = key;
      else store.dispatch({ kind: 'toast', toast: { kind: 'good', title: 'models.added', values: { model: name }, action: 'openModel', modelKey: key } });
    },
  });
  const { hf } = browser;
  const { active } = hf;
  // Each time the window opens it starts from the whole list, or from what it was opened for. A
  // download that is still running is where the person left it; one that has ended has been read.
  useEffect(() => {
    if (!open) return;
    added.current = null;
    setAll(false);
    setFirst(true);
    setLocal(start !== null && 'local' in start && !active ? start.local : null);
    if (active) return;
    hf.leaveRun();
    browser.reset();
    if (target !== null) hf.seek(target);
    // Only the opening sets the window: what changes under it must not.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);

  const leave = (): void => {
    const key = added.current;
    added.current = null;
    onOpenChange(false);
    if (key !== null) void navigate(modelPath(key));
  };
  // A list that was left for a model or the form gives the focus back to the row, not to the field.
  const away = local !== null || browser.family !== null || hf.open !== null;
  useEffect(() => {
    if (away) setFirst(false);
  }, [away]);

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (next) onOpenChange(true);
        else leave();
      }}
    >
      <DialogWindow
        title={t('models.addSheet.title')}
        closeLabel={t('models.addSheet.close')}
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          opener.current?.focus();
        }}
        onEscapeKeyDown={(event) => {
          // Esc first empties the field a person types in.
          const field = document.activeElement;
          if (!(field instanceof HTMLInputElement) || field.type !== 'search' || field.value === '') return;
          event.preventDefault();
          hf.setQuery('');
        }}
      >
        {local === null
          ? <Content browser={browser} fixed={fixed} all={all} onShowAll={() => { setAll(true); }} first={first} onLocal={setLocal} onLeave={leave} />
          : <LocalModelForm start={local} backend={backend} taken={taken} onClose={() => { onOpenChange(false); }} onBack={backend === undefined ? () => { setLocal(null); } : undefined} />}
      </DialogWindow>
    </Dialog>
  );
}
