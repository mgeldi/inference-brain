import { useAppState } from '../../app/AppContext';
import { Select, type SelectItem } from '../../components/ui/Select';
import { useI18n } from '../../i18n/react';
import { releaseChoices } from './releaseModels';
import type { HuggingFace } from './useHuggingFace';

export function ReleasePicker({ hf }: { readonly hf: HuggingFace }) {
  const { t } = useI18n();
  const os = useAppState((state) => state.product?.hardware.os);
  const choices = releaseChoices(os, hf.engine);
  if (choices.length === 0) return null;

  const groups = new Map<string, SelectItem[]>();
  const options = new Map(choices.map((choice) => [choice.backend + '/' + choice.repo + '/' + choice.file, choice]));
  for (const [value, choice] of options) {
    const items = groups.get(choice.group) ?? [];
    items.push({ value, label: choice.label });
    groups.set(choice.group, items);
  }
  const label = t('hf.search.releases');
  return (
    <Select
      label={label}
      placeholder={label}
      entries={Array.from(groups, ([group, items]) => ({ group, items }))}
      value=""
      disabled={hf.busySearch}
      className="w-fit max-w-full"
      onValueChange={(value) => {
        const choice = options.get(value);
        if (choice !== undefined) hf.seek({ repo: choice.repo, file: choice.file, release: choice });
      }}
    />
  );
}
