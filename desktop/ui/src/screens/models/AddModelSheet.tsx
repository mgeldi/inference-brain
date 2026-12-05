// "Add a model": the side panel that registers a model already on this PC. The path comes from the
// native picker (a file or a folder) or is pasted, the name becomes the key, the engine is one of
// the installed ones. Nothing is copied or moved; the product service checks the path against the
// disk, and a job that fails says why inside the panel. The mockups draw no such panel, so it is
// the design system's side panel with its field rows.
import { FolderOpen, File } from 'lucide-react';
import { useEffect, useMemo, useRef, useState, type RefObject } from 'react';
import { useNavigate } from 'react-router';

import { useApi, useAppState, useStore } from '../../app/AppContext';
import { modelPath } from '../../app/routes';
import { Button } from '../../components/ui/Button';
import { Field, FieldMessage, Input } from '../../components/ui/Field';
import { Select } from '../../components/ui/Select';
import { Sheet, SheetContent, SheetFooter } from '../../components/ui/Sheet';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '../../components/ui/Tabs';
import { useI18n } from '../../i18n/react';
import { HuggingFacePanel } from '../huggingface/HuggingFacePanel';
import { OfferButton, OfferSummary } from '../huggingface/Offer';
import { releaseRuntimes } from '../huggingface/releaseModels';
import { useHuggingFace, type Target } from '../huggingface/useHuggingFace';
import { modelsFolderOf } from '../settings/defaultModels';
import { DEFAULT_CONTEXT, draftOf, freeTokenRefusalOf, errorsOf, faultOf, folderGgufOf, holderOf, nameFrom, nameOfPath, runtimeChoice, runtimeFor, type AddForm } from './addModel';
import { strataRefusalOf } from './finishSetup';
import { useRunAction } from './jobs';
import { VLLM_RELEASES, isModelId, supportsVllmReleases } from './vllmReleases';

interface AddModelSheetProps {
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  /** The model keys the catalog has: a new key is made unique against them. */
  readonly taken: ReadonlySet<string>;
  /** What had the focus when the panel opened: it gets it back when the panel closes. */
  readonly opener: RefObject<HTMLElement | null>;
  /**
   * Where to open: on the Hugging Face tab, searching for a suggestion's own repository (`target`)
   * or for nothing yet. `null` opens on the tab of this PC, as it always has.
   */
  readonly start?: HubStart | null;
  /** The engine catalog this sheet was opened from. */
  readonly backend?: string;
  readonly vllmModel?: string | null;
}

/** A way to open the panel on the Hugging Face tab: for a suggestion's repository, or for a search of the person's own. */
export interface HubStart {
  readonly target: Target | null;
  readonly existingPath?: string;
}

const EMPTY: AddForm = { path: '', name: '', runtimeId: '', context: DEFAULT_CONTEXT };

/** Where the model comes from: a file already on this PC, or the Hugging Face hub. */
type Source = 'pc' | 'hub';

export function AddModelSheet({ open, onOpenChange, taken, opener, start = null, backend, vllmModel }: AddModelSheetProps) {
  const { t, dynamic } = useI18n();
  const api = useApi();
  const store = useStore();
  const navigate = useNavigate();
  const run = useRunAction();
  const runtimes = useAppState((state) => state.product?.runtimes);
  const rows = useAppState((state) => state.dashboard?.models.models);
  const support = useAppState((state) => state.product?.support);
  const modelDir = useAppState((state) => modelsFolderOf(state.product));
  const target = backend === undefined ? null : start?.target ?? null;
  const existingPath = target === null ? undefined : start?.existingPath;
  const installed = useMemo(() => {
    if (target?.release !== undefined) return releaseRuntimes(runtimes ?? [], target.release);
    return backend === undefined ? runtimes ?? [] : (runtimes ?? []).filter((runtime) => runtime.backend === backend);
  }, [runtimes, backend, target?.release]);
  const [form, setForm] = useState<AddForm>(EMPTY);
  const [tried, setTried] = useState(false);
  const [busy, setBusy] = useState(false);
  const [refusal, setRefusal] = useState<string | null>(null);
  /** The card that already holds the refused file: the refusal offers it as a link. */
  const [holderCard, setHolderCard] = useState<string | null>(null);
  const [source, setSource] = useState<Source>('pc');
  const opened = useRef(open);
  opened.current = open;
  const mounted = useRef(true);
  /** A native picker is open: a second one is not asked for until it closes. */
  const picking = useRef(false);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  // A verified download is a model of the catalog, and the person is taken to it (F9): the panel
  // says so in place, and leaving the panel opens that model's page. A panel that was closed
  // meanwhile gets the toast the other way of adding a model has, and the toast offers "Open".
  const added = useRef<string | null>(null);
  const hf = useHuggingFace({
    visible: open,
    engine: backend ?? null,
    catalogTarget: target,
    followExisting: backend === undefined,
    onAdded: ({ key, name }) => {
      if (!opened.current) {
        store.dispatch({
          kind: 'toast',
          toast: { kind: 'good', title: 'models.added', values: { model: name }, action: 'openModel', modelKey: key },
        });
        return;
      }
      added.current = key;
    },
  });
  const { active, leaveRun, seek } = hf;
  // Each time the panel opens it starts empty, with the first installed engine chosen. A download
  // that is still running is where the person left it (the Hugging Face tab); one that has ended
  // has been read, and the tab starts from its results.
  useEffect(() => {
    if (!open) return;
    added.current = null;
    const reference = vllmModel && isModelId(vllmModel) ? vllmModel : null;
    const runtimeId = reference === null ? installed[0]?.id : installed.find((runtime) => runtime.backend === 'vllm' && supportsVllmReleases(runtime.version))?.id;
    setForm({
      ...EMPTY, runtimeId: runtimeId ?? '',
      ...(reference === null ? {} : { modelRef: reference, name: VLLM_RELEASES.find((entry) => entry.value === reference)?.label ?? nameOfPath(reference) }),
      ...(existingPath === undefined ? {} : {
        path: existingPath, name: target?.release?.reviewedShards ? target.release.label : nameFrom(existingPath),
        context: String(target?.release?.defaults?.context ?? DEFAULT_CONTEXT),
      }),
    });
    setTried(false);
    setBusy(false);
    setRefusal(null);
    setSource(active || (start !== null && existingPath === undefined) ? 'hub' : 'pc');
    if (!active) leaveRun();
    if (start?.target != null && existingPath === undefined && !active) seek(start.target);
    // Only the opening resets the form: a runtime list that changes under it must not.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);

  const vllmRuntimes = installed.filter((runtime) => runtime.backend === 'vllm');
  const currentVllm = vllmRuntimes.filter((runtime) => supportsVllmReleases(runtime.version));
  const vllm = currentVllm.find((runtime) => runtime.id === form.runtimeId) ?? currentVllm[0];
  const chosenRelease = VLLM_RELEASES.find((entry) => entry.value === form.modelRef);
  const remote = form.modelRef != null;
  const errors = errorsOf(form, installed);
  const shown = tried ? errors : {};
  const set = (change: Partial<AddForm>): void => {
    setForm((current) => ({ ...current, ...change }));
  };

  const choose = async (kind: 'file' | 'folder'): Promise<void> => {
    // One native picker at a time, and none once the form is being sent: a second press (or a key
    // that reached the button while the first picker closed) opened a picker over the window after
    // the submit.
    if (picking.current || busy || !open) return;
    picking.current = true;
    const path = await api.pickPath(kind, {
      ...(modelDir ? { defaultPath: modelDir } : {}),
      ...(kind === 'file' ? { filters: [{ name: t('models.addSheet.modelFiles'), extensions: ['gguf', 'ninfer', 'basalt', 'strata'] }, { name: t('models.addSheet.allFiles'), extensions: ['*'] }] } : {}),
    })
      .catch(() => null)
      .finally(() => {
        picking.current = false;
      });
    if (path === null || !mounted.current) return;
    const stand = nameFrom(path);
    setForm((current) => ({
      ...current,
      path,
      name: current.name.trim() === '' ? stand : current.name,
      runtimeId: runtimeFor(path, installed, support ?? []) ?? current.runtimeId,
    }));
    // The name the card will get (the file's header, the library's label): proposed in place of the
    // file's name as long as the person has not typed one. The file's name stands meanwhile.
    const proposed = await api.modelName(path).catch(() => null);
    if (proposed === null || proposed.trim() === '') return;
    setForm((current) => (current.path === path && current.name === stand ? { ...current, name: proposed } : current));
  };

  const submit = async (): Promise<void> => {
    setTried(true);
    setRefusal(null);
    setHolderCard(null);
    const draft = Object.keys(errors).length === 0 ? draftOf(form, installed, taken) : null;
    if (draft === null) return;
    setBusy(true);
    const local = existingPath !== undefined && target !== null;
    const outcome = await run({
      action: local ? 'register_backend_model' : 'register_model',
      ...(local && target.release?.reviewedShards ? { reviewed_shards: target.release.reviewedShards } : {}),
      draft: local ? { ...draft, model_ref: target.repo, fields: target.release?.defaults?.fields ?? draft.fields } : draft,
    });
    if (!mounted.current) return;
    setBusy(false);
    if (!outcome.ok) {
      const holder = holderOf(outcome.result);
      const name = rows?.find((row) => row.key === holder)?.display_name ?? holder;
      setHolderCard(holder);
      const fault = faultOf(outcome.result);
      const freetoken = freeTokenRefusalOf(outcome.result);
      const strata = strataRefusalOf(outcome.result);
      const inside = folderGgufOf(outcome.result);
      const reader = inside === null ? null : runtimeFor(inside, installed, support ?? []);
      if (inside !== null && reader !== null) {
        // The folder holds a GGUF model: the form now names that file and an engine that reads it,
        // and the person adds it with one more press.
        setForm((current) => ({ ...current, path: inside, runtimeId: reader }));
        setRefusal(t('models.addSheet.folderGguf', { file: nameOfPath(inside) }));
      } else if (fault !== null) setRefusal(t(`models.addSheet.unsound.${fault}`));
      else if (freetoken !== null) setRefusal(t('models.fit.freetokenArchitecture', { architecture: freetoken }));
      else if (strata !== null) setRefusal(t(`models.addSheet.strata.${strata.reason}`, { architecture: strata.architecture }));
      else if (name !== null) setRefusal(t('models.addSheet.taken', { model: name }));
      else setRefusal(outcome.words === '' ? t('models.addSheet.failedNone') : t('models.addSheet.failed', { reason: outcome.words }));
      return;
    }
    onOpenChange(false);
    store.dispatch({ kind: 'toast', toast: { kind: 'good', title: 'models.added', values: { model: draft.display_name } } });
  };

  const close = (): void => {
    onOpenChange(false);
  };
  /**
   * The way out of the panel. A download that wrote its row while the panel was open ends on that
   * model's page: the person read the panel's "added" line, and the model they asked for is what
   * the window shows them next.
   */
  const leave = (): void => {
    const key = added.current;
    added.current = null;
    onOpenChange(false);
    if (key !== null) void navigate(modelPath(key));
  };

  return (
    <Sheet
      open={open}
      onOpenChange={(next) => {
        if (next) onOpenChange(true);
        else leave();
      }}
    >
      <Tabs
        value={source}
        onValueChange={(next) => {
          setSource(next === 'hub' ? 'hub' : 'pc');
        }}
        className="contents"
      >
        <SheetContent
          onCloseAutoFocus={(event) => {
            event.preventDefault();
            opener.current?.focus();
          }}
          title={t('models.addSheet.title')}
          closeLabel={t('models.addSheet.close')}
          tabs={
            backend === undefined ? <TabsList aria-label={t('hf.tab.label')}>
              <TabsTrigger value="pc">{t('hf.tab.pc')}</TabsTrigger>
              <TabsTrigger value="hub">{t('hf.tab.hub')}</TabsTrigger>
            </TabsList> : undefined
          }
          footer={
            source === 'hub' ? (
              hf.open !== null && hf.run === null ? (
                <SheetFooter summary={<OfferSummary hf={hf} id="hf-offer" />}>
                  <Button onClick={leave}>{t('models.addSheet.close')}</Button>
                  <OfferButton hf={hf} describedBy="hf-offer" />
                </SheetFooter>
              ) : (
                <SheetFooter>
                  <Button onClick={leave}>{t('models.addSheet.close')}</Button>
                </SheetFooter>
              )
            ) : (
              <SheetFooter>
                <Button onClick={close}>{t('models.addSheet.cancel')}</Button>
                <Button
                  variant="primary"
                  busy={busy}
                  disabled={busy}
                  onClick={() => {
                    void submit();
                  }}
                >
                  {busy ? t('models.addSheet.submitting') : t(existingPath === undefined ? 'models.addSheet.submit' : 'hf.addExistingFile')}
                </Button>
              </SheetFooter>
            )
          }
        >
          <TabsContent value="hub" className="outline-none">
            <HuggingFacePanel hf={hf} onDone={leave} offer="elsewhere" catalogTarget={target} />
          </TabsContent>
          <TabsContent value="pc" className="grid gap-6 outline-none">
            <p className="m-0 text-fg-2">{t(remote ? 'models.addSheet.vllmReferenceLede' : 'models.addSheet.lede')}</p>
            {vllmRuntimes.length > 0 && !vllmModel && (
              <Field label={t('models.addSheet.vllmRelease')} hint={vllm === undefined ? t('models.addSheet.vllmUpdate') : undefined}>
                {(control) => (
                  <Select
                    id={control.id}
                    label={t('models.addSheet.vllmRelease')}
                    value={remote ? chosenRelease?.value ?? 'custom' : 'local'}
                    disabled={vllm === undefined}
                    entries={[
                      { label: t('models.addSheet.localSource'), value: 'local' },
                      ...VLLM_RELEASES,
                      { label: t('models.addSheet.vllmCustom'), value: 'custom' },
                    ]}
                    onValueChange={(value) => {
                      if (vllm === undefined) return;
                      if (value === 'local') {
                        set({ modelRef: null, name: nameFrom(form.path) });
                        return;
                      }
                      const release = VLLM_RELEASES.find((entry) => entry.value === value);
                      set({ modelRef: release?.value ?? '', name: release?.label ?? '', runtimeId: vllm.id });
                    }}
                    className="w-full"
                  />
                )}
              </Field>
            )}
            {remote && (
              <Field label={t('models.addSheet.vllmId')} hint={t('models.addSheet.vllmReferenceHint')}
                message={shown.path === undefined ? undefined : dynamic(shown.path)} tone={shown.path === undefined ? 'neutral' : 'error'}>
                {(control) => (
                  <Input {...control} mono value={form.modelRef ?? ''} readOnly={Boolean(vllmModel)} spellCheck={false}
                    onChange={(event) => {
                      const id = event.target.value;
                      const rename = form.name === '' || form.name === chosenRelease?.label || form.name === nameOfPath(form.modelRef ?? '');
                      set({ modelRef: id, ...(rename ? { name: nameOfPath(id) } : {}) });
                    }}
                  />
                )}
              </Field>
            )}
            {chosenRelease?.requirements && <p className="m-0 text-fg-2">{dynamic(chosenRelease.requirements)}</p>}
            {!remote && (
              <Field label={t('models.addSheet.path')} hint={t('models.addSheet.pathHint')} message={shown.path === undefined ? undefined : dynamic(shown.path)} tone={shown.path === undefined ? 'neutral' : 'error'}>
                {(control) => (
                  <>
                    <Input
                      {...control}
                      mono
                      value={form.path}
                      readOnly={existingPath !== undefined}
                      autoComplete="off"
                      spellCheck={false}
                      onChange={(event) => {
                        set({ path: event.target.value });
                      }}
                    />
                    {existingPath === undefined && <div className="flex flex-wrap gap-1.5">
                      <Button
                        size="sm"
                        icon={File}
                        onClick={() => {
                          void choose('file');
                        }}
                      >
                        {t('models.addSheet.chooseFile')}
                      </Button>
                      <Button
                        size="sm"
                        icon={FolderOpen}
                        onClick={() => {
                          void choose('folder');
                        }}
                      >
                        {t('models.addSheet.chooseFolder')}
                      </Button>
                    </div>}
                  </>
                )}
              </Field>
            )}
            {!remote && /(?:^|[\\/])Inkling-2-Mini-/i.test(form.path) && installed.some((runtime) => runtime.id === form.runtimeId && runtime.backend === 'strata') && (
              <p className="m-0 text-fg-2">{t('hf.download.strataInklingSetup')}</p>
            )}
            <Field label={t('models.addSheet.name')} hint={t('models.addSheet.nameHint')} message={shown.name === undefined ? undefined : dynamic(shown.name)} tone={shown.name === undefined ? 'neutral' : 'error'}>
              {(control) => (
                <Input
                  {...control}
                  value={form.name}
                  autoComplete="off"
                  onChange={(event) => {
                    set({ name: event.target.value });
                  }}
                />
              )}
            </Field>
            <Field label={t('models.addSheet.engine')} message={installed.length === 0 ? t('models.addSheet.engineNone') : shown.engine === undefined ? undefined : dynamic(shown.engine)} tone={installed.length === 0 || shown.engine !== undefined ? 'error' : 'neutral'}>
              {(control) => (
                <Select
                  id={control.id}
                  label={t('models.addSheet.engine')}
                  value={form.runtimeId}
                  onValueChange={(runtimeId) => {
                    const local = form.modelRef != null && !currentVllm.some((runtime) => runtime.id === runtimeId);
                    set(local ? { runtimeId, modelRef: null, name: nameFrom(form.path) } : { runtimeId });
                  }}
                  disabled={installed.length === 0}
                  entries={installed.map((runtime) => ({ value: runtime.id, label: runtimeChoice(runtime) }))}
                  className="w-full"
                />
              )}
            </Field>
            <Field label={t('models.addSheet.context')} hint={t('models.addSheet.contextHint')} message={shown.context === undefined ? undefined : dynamic(shown.context)} tone={shown.context === undefined ? 'neutral' : 'error'}>
              {(control) => (
                <Input
                  {...control}
                  numeric
                  inputMode="numeric"
                  value={form.context}
                  autoComplete="off"
                  onChange={(event) => {
                    set({ context: event.target.value });
                  }}
                />
              )}
            </Field>
            {refusal === null ? null : (
              <div role="alert">
                <FieldMessage tone="error">{refusal}</FieldMessage>
                {holderCard === null ? null : (
                  <Button
                    variant="ghost"
                    className="mt-1.5"
                    size="sm"
                    onClick={() => {
                      onOpenChange(false);
                      void navigate(modelPath(holderCard));
                    }}
                  >
                    {t('models.addSheet.openCard')}
                  </Button>
                )}
              </div>
            )}
          </TabsContent>
        </SheetContent>
      </Tabs>
    </Sheet>
  );
}
