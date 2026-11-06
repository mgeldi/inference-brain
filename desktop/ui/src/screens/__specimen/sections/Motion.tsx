import { useState } from 'react';

import { StateGlyph } from '../../../components/state/StateGlyph';
import { Skeleton } from '../../../components/ui/Skeleton';
import { Switch } from '../../../components/ui/Switch';
import { MOTION } from '../docs';
import { Code, Cols, DocTable, RowFlex, Section, Stage, Sub, Td, Th, Tr } from '../layout';
import { useCopy } from '../SpecimenContext';
import { sectionOf } from './sectionOf';

export function Motion() {
  const c = useCopy();
  const section = sectionOf('motion');
  const [hidden, setHidden] = useState(false);
  const [token, value, use] = MOTION.head;
  return (
    <Section {...section}>
      <Cols>
        <Stage flush>
          <DocTable>
            <thead>
              <tr>
                <Th>{token}</Th>
                <Th right>{value}</Th>
                <Th>{use}</Th>
              </tr>
            </thead>
            <tbody>
              {MOTION.rows.map(([name, amount, role]) => (
                <Tr key={name}>
                  <Td>
                    <Code>{name}</Code>
                  </Td>
                  <Td right>{amount}</Td>
                  <Td note>{role}</Td>
                </Tr>
              ))}
            </tbody>
          </DocTable>
        </Stage>
        <Stage>
          <Sub first title={MOTION.pauseTitle} />
          <p className="m-0 mb-3 text-fg-2">{MOTION.pauseText}</p>
          <RowFlex className="gap-5">
            <span className="flex items-center gap-1.5 font-medium">
              <StateGlyph name="loading" />
              {c.state.loading}
            </span>
            <span className="flex items-center gap-1.5 font-medium">
              <StateGlyph name="restoring" />
              {c.state.restoring}
            </span>
            <Skeleton className="h-3 w-[120px]" />
            <Switch
              label={c.motion.simulateHidden}
              checked={hidden}
              onCheckedChange={(next) => {
                setHidden(next);
                if (next) document.documentElement.dataset.window = 'hidden';
                else delete document.documentElement.dataset.window;
              }}
            />
          </RowFlex>
        </Stage>
      </Cols>
    </Section>
  );
}
