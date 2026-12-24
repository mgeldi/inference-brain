// The form of "Add a model" that registers what is on this PC already, or a vLLM model by its ID. The
// path comes from the native picker (a file or a folder) or is pasted, the name becomes the key, the
// engine is one of the installed ones. Nothing is copied or moved; the product service checks the
// path against the disk, and a job that fails says why inside the form.
import { ArrowLeft, FolderOpen, File } from 'lucide-react';
import { useEffect, useMemo, useRef, useState } from 'react';
import { useNavigate } from 'react-router';

import { useApi, useAppState, useStore } from '../../../app/AppContext';
import { modelPath } from '../../../app/routes';
import { Button } from '../../../components/ui/Button';
import { DialogWindowBody } from '../../../components/ui/Dialog';
import { Field, FieldMessage, Input } from '../../../components/ui/Field';
import { Select } from '../../../components/ui/Select';
import { SheetFooter } from '../../../components/ui/Sheet';
import { useI18n } from '../../../i18n/react';
import { releaseRuntimes } from '../../huggingface/releaseModels';
import type { Target } from '../../huggingface/useHuggingFace';
import { modelsFolderOf } from '../../settings/defaultModels';
import { DEFAULT_CONTEXT, draftOf, errorsOf, faultOf, folderGgufOf, holderOf, nameFrom, nameOfPath, runtimeChoice, runtimeFor, type AddForm } from '../addModel';
import { strataRefusalOf } from '../finishSetup';
import { useRunAction } from '../jobs';
import { VLLM_RELEASES, isModelId, supportsVllmReleases } from '../vllmReleases';

/** What the form starts with. */
export interface LocalStart {
  /** A path the person typed into the search. */
  readonly path?: string;
  /** A model vLLM takes by its ID. */
  readonly vllmModel?: string;
  /** The catalog entry whose file is on this PC already, at `path`: the path is given. */
  readonly target?: Target;
}

interface LocalModelFormProps {
  readonly start: LocalStart;
  /** The engine whose page opened the window: only its builds are offered. */
  readonly backend?: string | undefined;
  /** The model keys the catalog has: a new key is made unique against them. */
  readonly taken: ReadonlySet<string>;
  /** Back to the list, where there is one. */
  readonly onBack?: (() => void) | undefined;
  readonly onClose: () => void;
}

const EMPTY: AddForm = { path: '', name: '', runtimeId: '', context: DEFAULT_CONTEXT };

export function LocalModelForm({ start, backend, taken, onBack, onClose }: LocalModelFormProps) {
  const { t, dynamic } = useI18n();
  const api = useApi();
  const store = useStore();
  const navigate = useNavigate();
  const run = useRunAction();
  const runtimes = useAppState((state) => state.product?.runtimes);
  const rows = useAppState((state) => state.dashboard?.models.models);
  const support = useAppState((state) => state.product?.support);
  const modelDir = useAppState((state) => modelsFolderOf(state.product));
  const { target = null, vllmModel } = start;
  const existingPath = target === null ? undefined : start.path;
  const installed = useMemo(() => {
    if (target?.release !== undefined) return releaseRuntimes(runtimes ?? [], target.release);
    return backend === undefined ? runtimes ?? [] : (runtimes ?? []).filter((runtime) => runtime.backend === backend);
  }, [runtimes, backend, target?.release]);
  const [form, setForm] = useState<AddForm>(() => {
    const reference = vllmModel && isModelId(vllmModel) ? vllmModel : null;
    if (reference !== null) {
      const runtimeId = installed.find((runtime) => runtime.backend === 'vllm' && supportsVllmReleases(runtime.version))?.id ?? '';
      return { ...EMPTY, runtimeId, modelRef: reference, name: VLLM_RELEASES.find((entry) => entry.value === reference)?.label ?? nameOfPath(reference) };
    }
    const runtimeId = installed[0]?.id ?? '';
    if (existingPath !== undefined) {
      return { path: existingPath, runtimeId, name: target?.release?.reviewedShards ? target.release.label : nameFrom(existingPath), context: String(target?.release?.defaults?.context ?? DEFAULT_CONTEXT) };
    }
    return start.path === undefined ? { ...EMPTY, runtimeId }
      : { ...EMPTY, path: start.path, name: nameFrom(start.path), runtimeId: runtimeFor(start.path, installed, support ?? []) ?? runtimeId };
  });
  const [tried, setTried] = useState(false);
  const [busy, setBusy] = useState(false);
  const [refusal, setRefusal] = useState<string | null>(null);
  /** The card that already holds the refused file: the refusal offers it as a link. */
  const [holderCard, setHolderCard] = useState<string | null>(null);
  const mounted = useRef(true);
  /** A native picker is open: a second one is not asked for until it closes. */
  const picking = useRef(false);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const currentVllm = installed.filter((runtime) => runtime.backend === 'vllm' && supportsVllmReleases(runtime.version));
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
    if (picking.current || busy) return;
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
      const strata = strataRefusalOf(outcome.result);
      const inside = folderGgufOf(outcome.result);
      const reader = inside === null ? null : runtimeFor(inside, installed, support ?? []);
      if (inside !== null && reader !== null) {
        // The folder holds a GGUF model: the form now names that file and an engine that reads it,
        // and the person adds it with one more press.
        setForm((current) => ({ ...current, path: inside, runtimeId: reader }));
        setRefusal(t('models.addSheet.folderGguf', { file: nameOfPath(inside) }));
      } else if (fault !== null) setRefusal(t(`models.addSheet.unsound.${fault}`));
      else if (strata !== null) setRefusal(t(`models.addSheet.strata.${strata.reason}`, { architecture: strata.architecture }));
      else if (name !== null) setRefusal(t('models.addSheet.taken', { model: name }));
      else setRefusal(outcome.words === '' ? t('models.addSheet.failedNone') : t('models.addSheet.failed', { reason: outcome.words }));
      return;
    }
    onClose();
    store.dispatch({ kind: 'toast', toast: { kind: 'good', title: 'models.added', values: { model: draft.display_name } } });
  };

  return (
    <>
      <DialogWindowBody className="gap-6">
        {onBack === undefined ? null : (
          <div>
            <Button variant="ghost" size="sm" icon={ArrowLeft} onClick={onBack} className="-ml-2.5">{t('addModel.back')}</Button>
          </div>
        )}
        <p className="m-0 text-fg-2">{t(remote ? 'models.addSheet.vllmReferenceLede' : 'models.addSheet.lede')}</p>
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
                  onClose();
                  void navigate(modelPath(holderCard));
                }}
              >
                {t('models.addSheet.openCard')}
              </Button>
            )}
          </div>
        )}
      </DialogWindowBody>
      <SheetFooter>
        <Button onClick={onClose}>{t('models.addSheet.cancel')}</Button>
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
    </>
  );
}
