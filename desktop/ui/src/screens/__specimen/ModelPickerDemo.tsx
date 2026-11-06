// The model picker as the specimen shows it: a field with a label and 48 invented models, alone in
// the controls and inside the dialog and the sheet, where its list opens above the scrim.
import { useMemo, useState } from 'react';

import { ModelPicker } from '../../components/domain/ModelPicker';
import { Field } from '../../components/ui/Field';
import { useI18n } from '../../i18n/react';
import { pickerWords } from '../models/pick';
import { sampleOptions } from './pickerSample';
import { useCopy } from './SpecimenContext';

export function ModelPickerDemo() {
  const c = useCopy();
  const i18n = useI18n();
  const words = useMemo(() => pickerWords(i18n), [i18n]);
  const options = useMemo(() => sampleOptions(i18n), [i18n]);
  const [value, setValue] = useState('');
  return (
    <Field label={c.connect.model}>
      {(control) => (
        <ModelPicker
          id={control.id}
          label={c.connect.model}
          className="w-full"
          options={options}
          words={words}
          value={value}
          placeholder={i18n.t('roles.editor.modelPlaceholder')}
          onValueChange={setValue}
        />
      )}
    </Field>
  );
}
