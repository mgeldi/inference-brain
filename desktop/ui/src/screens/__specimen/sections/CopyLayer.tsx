import { ArrowLeftRight } from 'lucide-react';

import { FitLabel } from '../../../components/state/FitLabel';
import { StatusPill } from '../../../components/state/StatusPill';
import { Button } from '../../../components/ui/Button';
import { COPY_LAYER } from '../docs';
import { DE, EN, type SpecimenCopy } from '../copy';
import { Cap, RowFlex, Section, Stage } from '../layout';
import { sectionOf } from './sectionOf';

function Sample({ copy, lang }: { readonly copy: SpecimenCopy; readonly lang: string }) {
  return (
    <RowFlex lang={lang}>
      <Button variant="primary">{copy.btn.loadModel}</Button>
      <Button icon={ArrowLeftRight}>{copy.btn.switchModel}</Button>
      <StatusPill state="lent" label={copy.state.lent} />
      <FitLabel tone="half" label={copy.fit.usesRam} />
    </RowFlex>
  );
}

export function CopyLayer() {
  const section = sectionOf('copy');
  const [english, german] = COPY_LAYER.rows;
  return (
    <Section {...section}>
      <Stage>
        <div className="grid items-center gap-x-4 gap-y-3 [grid-template-columns:120px_minmax(0,1fr)] max-[639px]:[grid-template-columns:1fr]">
          <span className="text-xs text-fg-3">{english}</span>
          <Sample copy={EN} lang="en" />
          <span className="text-xs text-fg-3" lang="de">
            {german}
          </span>
          <Sample copy={DE} lang="de" />
        </div>
        <Cap>{COPY_LAYER.caption}</Cap>
      </Stage>
    </Section>
  );
}
