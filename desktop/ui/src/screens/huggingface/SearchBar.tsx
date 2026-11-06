// The search field of the Hugging Face panel. Searching is a deliberate act: the field is a form,
// Enter and the button submit it, and typing alone never reaches the hub. While a search runs the
// button becomes "Cancel search"; a search with nothing in it says what is missing and sends nothing.
import { Search, X } from 'lucide-react';

import { Button } from '../../components/ui/Button';
import { Field, Input } from '../../components/ui/Field';
import { useI18n } from '../../i18n/react';
import type { HuggingFace } from './useHuggingFace';

export function SearchBar({ hf }: { readonly hf: HuggingFace }) {
  const { t } = useI18n();
  // The busy time is the search's own and the cancel's: one button place, two buttons, and a mouse
  // that ends where it began must not find a submit button there.
  const searching = hf.busySearch;
  const invalid = hf.search.phase === 'invalid';
  return (
    <form
      role="search"
      aria-label={t('hf.search.label')}
      onSubmit={(event) => {
        event.preventDefault();
        hf.runSearch();
      }}
    >
      <Field
        label={t('hf.search.label')}
        hint={t('hf.search.hint')}
        message={invalid ? t('hf.search.needQuery') : undefined}
        tone={invalid ? 'error' : 'neutral'}
      >
        {(control) => (
          <div className="flex items-start gap-1.5">
            <div className="min-w-0 flex-1">
              <Input
                {...control}
                leading={Search}
                type="search"
                enterKeyHint="search"
                autoComplete="off"
                spellCheck={false}
                placeholder={t('hf.search.placeholder')}
                value={hf.query}
                disabled={searching}
                onChange={(event) => {
                  hf.setQuery(event.target.value);
                }}
              />
            </div>
            {searching ? (
              <Button icon={X} onClick={hf.cancelSearch}>
                {t('hf.search.cancel')}
              </Button>
            ) : (
              <Button type="submit" icon={Search}>
                {t('hf.search.submit')}
              </Button>
            )}
          </div>
        )}
      </Field>
    </form>
  );
}
