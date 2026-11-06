import { LITERAL, MODEL } from '../sample';
import { TYPE_NOTES, TYPE_ROWS } from '../docs';
import { Tag } from '../../../components/ui/Tag';
import { Cap, Code, Cols, DocTable, RowFlex, Section, Stage, Sub, Td, Tr } from '../layout';
import { useCopy, useNumber } from '../SpecimenContext';
import { sectionOf } from './sectionOf';

export function Typography() {
  const c = useCopy();
  const n = useNumber();
  const section = sectionOf('type');
  const samples = [
    <span key="display" className="flex items-baseline gap-2">
      <b className="text-display leading-[48px] font-medium tabular-nums">{n(128)}</b>
      <span className="text-fg-2">{c.type.tokensPerSecond}</span>
    </span>,
    <span key="xl" className="text-xl font-semibold">
      {MODEL.name}
    </span>,
    <span key="lg" className="text-lg font-semibold">
      {c.btn.getModel}
    </span>,
    <span key="md" className="text-md font-medium">
      {LITERAL.scout}
    </span>,
    <span key="sm6" className="font-semibold">
      {c.chart.decodeSpeed}
    </span>,
    <span key="sm5" className="font-medium">
      {c.btn.switchModel}
    </span>,
    <span key="sm">{c.type.body}</span>,
    <span key="xs" className="text-xs text-fg-3">
      {c.type.helper}
    </span>,
    <span key="2xs" className="text-2xs text-fg-3">
      {LITERAL.stops}
    </span>,
    <Code key="code">{LITERAL.codeLine}</Code>,
  ];
  return (
    <Section {...section}>
      <Stage>
        {TYPE_ROWS.map((row, index) => (
          <div
            key={row.name}
            className="grid items-baseline gap-5 border-t border-line py-3.5 first:border-t-0 first:pt-0 [grid-template-columns:150px_minmax(0,1fr)_260px] max-[1099px]:[grid-template-columns:110px_minmax(0,1fr)]"
          >
            <Code className="text-fg-2">{row.name}</Code>
            <div className="min-w-0">{samples[index]}</div>
            <span className="text-xs leading-[18px] text-fg-3 max-[1099px]:hidden">
              {row.meta[0]}
              <br />
              {row.meta[1]}
            </span>
          </div>
        ))}
      </Stage>
      <Cols className="mt-5">
        <Stage>
          <Sub first title={TYPE_NOTES.tabularTitle} />
          <DocTable className="w-auto">
            <tbody>
              {[
                [c.memory.weights, 21.4],
                [c.memory.cache, 4.1],
                [c.memory.engine, 11.3],
              ].map(([label, value]) => (
                <Tr key={String(label)}>
                  <Td className="text-fg-2">{label}</Td>
                  <Td right>{n(Number(value), 1)}</Td>
                </Tr>
              ))}
            </tbody>
          </DocTable>
          <Cap>{TYPE_NOTES.tabularCaption}</Cap>
        </Stage>
        <Stage>
          <Sub first title={TYPE_NOTES.literalTitle} />
          <RowFlex>
            <Code>{MODEL.id}</Code>
            <span className="text-fg-3">{TYPE_NOTES.literalCaptions[0]}</span>
          </RowFlex>
          <RowFlex className="mt-2">
            <span className="tabular-nums">{c.type.measure}</span>
            <span className="text-fg-3">{TYPE_NOTES.literalCaptions[1]}</span>
          </RowFlex>
          <RowFlex className="mt-2">
            <Tag>{MODEL.quant}</Tag>
            <span className="text-fg-3">{TYPE_NOTES.literalCaptions[2]}</span>
          </RowFlex>
        </Stage>
      </Cols>
    </Section>
  );
}
