import { useState } from 'react';

import { Input } from '../../../components/ui/Field';
import { Switch } from '../../../components/ui/Switch';
import { Kbd, Tag } from '../../../components/ui/Tag';
import { ARROW_DOWN, ARROW_LEFT, ARROW_RIGHT, ARROW_UP, MIDDLE_DOT } from '../../../lib/symbols';
import { A11Y } from '../docs';
import { Cols, DocTable, RowFlex, Section, Stage, Sub, Td, Th, Tr } from '../layout';
import { LITERAL } from '../sample';
import { useCopy } from '../SpecimenContext';
import { sectionOf } from './sectionOf';


export function Accessibility() {
  const c = useCopy();
  const section = sectionOf('a11y');
  const [more, setMore] = useState(false);
  const [keys, does] = A11Y.keysHead;
  const rows: readonly { readonly keys: readonly string[]; readonly text: string }[] = [
    { keys: [c.nav.searchKey], text: c.keys.palette },
    { keys: [c.keys.g, c.keys.h, MIDDLE_DOT, c.keys.g, c.keys.m], text: c.keys.go },
    { keys: [c.keys.esc], text: c.keys.close },
    { keys: [ARROW_UP, ARROW_DOWN], text: c.keys.move },
    { keys: [ARROW_LEFT, ARROW_RIGHT], text: c.keys.segments },
    { keys: [c.keys.enter, MIDDLE_DOT, c.keys.space], text: c.keys.activate },
  ];
  return (
    <Section {...section}>
      <Cols>
        <Stage flush>
          <DocTable>
            <thead>
              <tr>
                <Th>{keys}</Th>
                <Th>{does}</Th>
              </tr>
            </thead>
            <tbody>
              {rows.map((row) => (
                <Tr key={row.text}>
                  <Td>
                    <span className="inline-flex flex-wrap items-center gap-1">
                      {row.keys.map((key, index) => (key === MIDDLE_DOT ? <span key={`dot-${String(index)}`}>{key}</span> : <Kbd key={`${key}-${String(index)}`}>{key}</Kbd>))}
                    </span>
                  </Td>
                  <Td className="text-fg-2">{row.text}</Td>
                </Tr>
              ))}
            </tbody>
          </DocTable>
        </Stage>
        <Stage>
          <Sub first title={A11Y.contrastTitle} note={A11Y.contrastNote} />
          <RowFlex className="gap-3">
            <Switch
              label={c.a11y.moreContrast}
              checked={more}
              onCheckedChange={(next) => {
                setMore(next);
                if (next) document.documentElement.dataset.contrast = 'more';
                else delete document.documentElement.dataset.contrast;
              }}
            />
            <Input className="w-[180px]" defaultValue="8081" aria-label={c.field.port} />
            <Tag>{LITERAL.quantMedium}</Tag>
          </RowFlex>
          <Sub title={A11Y.motionTitle} />
          <p className="m-0 text-fg-2">{A11Y.motionText}</p>
        </Stage>
      </Cols>
    </Section>
  );
}
