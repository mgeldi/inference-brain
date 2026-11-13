// The defaults of General: the model a start loads when nothing else is remembered, the fallback
// model, and the folder the catalog's model files are looked up in. Each is a catalog setting the
// daemon takes up when it next reloads the catalog (no restart), written with the same
// `save_settings` as the port; a refusal is told under the row in the daemon's words. The folder
// row shows the path the product resolves and opens that same folder in the desktop's file manager.
import { FolderOpen } from 'lucide-react';

import { useApi, useAppState } from '../../../app/AppContext';
import { Button } from '../../../components/ui/Button';
import { useI18n } from '../../../i18n/react';
import { defaultName, fallbackName, shownKey } from '../../../lib/defaultModel';
import { middleTruncate, shownPath } from '../../../lib/pathText';
import { modelsFolderOf, NONE, fallbackValue, modelEntries, namedModels, saveSetting } from '../defaultModels';
import { SetRow } from '../layout';
import { KEYS, text } from '../model';
import { SelectRow } from '../rows';
import { useRunAction, useSetting } from '../useAction';

/** What the two model rows read: the rows, the saved settings, and what the daemon serves as the default. */
function useCatalog() {
  const catalog = useAppState((state) => state.product?.catalog ?? null);
  const served = useAppState((state) => state.dashboard?.models.default_model ?? null);
  const expert = useAppState((state) => state.prefs?.mode === 'expert');
  return { rows: catalog?.models ?? [], settings: catalog?.settings ?? null, served, expert };
}

export function DefaultModelRow() {
  const { t } = useI18n();
  const run = useRunAction();
  const { rows, settings, served, expert } = useCatalog();
  const current = shownKey(defaultName(settings, served), namedModels(rows));
  return (
    <SelectRow
      id="general-default-model"
      label={t('settings.general.defaultModel')}
      keyName={expert ? KEYS.defaultModel : undefined}
      description={t('settings.general.defaultModelHint')}
      value={current ?? ''}
      placeholder={t('settings.general.modelChoose')}
      entries={modelEntries(rows, current)}
      disabled={rows.length === 0}
      write={(next) => run(saveSetting(KEYS.defaultModel, next))}
    />
  );
}

export function FallbackModelRow() {
  const { t } = useI18n();
  const run = useRunAction();
  const { rows, settings, expert } = useCatalog();
  const current = shownKey(fallbackName(settings), namedModels(rows));
  return (
    <SelectRow
      id="general-fallback-model"
      label={t('settings.general.fallbackModel')}
      keyName={expert ? KEYS.fallbackModel : undefined}
      description={t('settings.general.fallbackModelHint')}
      value={current ?? NONE}
      entries={modelEntries(rows, current, t('settings.general.fallbackNone'))}
      disabled={rows.length === 0}
      write={(next) => run(saveSetting(KEYS.fallbackModel, fallbackValue(next)))}
    />
  );
}

export function ModelsFolderRow() {
  const { t } = useI18n();
  const api = useApi();
  const run = useRunAction();
  const product = useAppState((state) => state.product ?? null);
  const { settings, expert } = useCatalog();
  // The row shows the folder the product resolves — not the bare word the catalog happens to hold —
  // and the shell opens that same folder, so the path a person reads is the path they are taken to.
  const folder = modelsFolderOf(product);
  const setting = useSetting<string | null>(text(settings ?? {}, KEYS.modelDir), (next) => run(saveSetting(KEYS.modelDir, next)));
  const choose = (): void => {
    api.shell.pickFolder(t('settings.general.modelsFolderTitle')).then(
      (picked) => {
        if (picked !== null && picked !== setting.value) void setting.set(picked);
      },
      () => undefined,
    );
  };
  return (
    <SetRow
      id="general-models-folder"
      label={t('settings.general.modelsFolder')}
      keyName={expert ? KEYS.modelDir : undefined}
      description={t('settings.general.modelsFolderHint')}
      message={setting.message}
    >
      <code className="min-w-0 truncate font-mono text-code text-fg-2" title={folder === null ? undefined : shownPath(folder)}>
        {folder === null ? t('settings.general.modelsFolderNone') : middleTruncate(shownPath(folder))}
      </code>
      <Button variant="ghost" size="sm" disabled={setting.busy} onClick={choose}>
        {t('settings.general.modelsFolderChange')}
      </Button>
      <Button
        variant="ghost"
        size="sm"
        icon={FolderOpen}
        disabled={folder === null}
        onClick={() => {
          // The shell names the folder, resolves it and opens it; a refusal is its log's line.
          void api.shell.openModelsFolder().catch(() => undefined);
        }}
      >
        {t('notice.open')}
      </Button>
    </SetRow>
  );
}
