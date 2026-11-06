import { cn } from '../../../lib/cn';
import { LAYOUT } from '../docs';
import { Cap, DocTable, Section, Stage, Sub, Td, Th, Tr } from '../layout';
import { sectionOf } from './sectionOf';

const BOX = 'overflow-hidden rounded-[4px] border border-dashed border-line-strong bg-surface px-1 py-[3px] text-2xs leading-4 whitespace-nowrap text-fg-3';

function Diagram({ kind, columns }: { readonly kind: string; readonly columns: string }) {
  const main =
    kind === 'wide' ? (
      <div className="grid gap-1 [grid-template-columns:7%_1fr_27%_7%]">
        <span />
        <div className={cn(BOX, 'h-[118px]')}>{LAYOUT.boxes.mainMax}</div>
        <div className={cn(BOX, 'h-[118px]')}>{LAYOUT.boxes.rail340}</div>
        <span />
      </div>
    ) : kind === 'rail' ? (
      <div className="grid gap-1 [grid-template-columns:1fr_30%]">
        <div className={cn(BOX, 'h-[118px]')}>{LAYOUT.boxes.mainFluid}</div>
        <div className={cn(BOX, 'h-[118px]')}>{LAYOUT.boxes.rail300}</div>
      </div>
    ) : (
      <>
        <div className={cn(BOX, 'h-14')}>{LAYOUT.boxes.main}</div>
        <div className={cn(BOX, 'h-14')}>{kind === 'compact' ? LAYOUT.boxes.stack : LAYOUT.boxes.overlay}</div>
      </>
    );
  return (
    <div className="relative grid h-[200px] gap-1 rounded-lg border border-line bg-ground p-1" style={{ gridTemplateColumns: columns }}>
      <div className="p-1 text-2xs text-fg-3">{kind === 'icons' ? LAYOUT.boxes.sidebarRail : LAYOUT.boxes.sidebar}</div>
      <div className="grid content-start gap-1 rounded-md border border-line bg-panel p-1.5">
        <div className={BOX}>{LAYOUT.boxes.topBar}</div>
        {main}
      </div>
    </div>
  );
}

export function Layout() {
  const section = sectionOf('layout');
  return (
    <Section {...section}>
      <div className="grid grid-cols-2 gap-6 max-[799px]:grid-cols-1">
        {LAYOUT.diagrams.map((diagram) => (
          <div key={diagram.label}>
            <Diagram kind={diagram.kind} columns={diagram.columns} />
            <div className="mt-2 flex flex-wrap justify-between gap-x-3 text-xs text-fg-2">
              <b className="font-medium text-fg">{diagram.label}</b>
              <span>{diagram.meta}</span>
            </div>
          </div>
        ))}
      </div>
      <Sub title={LAYOUT.scalingTitle} note={LAYOUT.scalingNote} />
      <Stage flush>
        <DocTable>
          <thead>
            <tr>
              {LAYOUT.scalingHead.map((head, index) => (
                <Th key={head} right={index > 0}>
                  {head}
                </Th>
              ))}
            </tr>
          </thead>
          <tbody>
            {LAYOUT.scalingRows.map((row) => (
              <Tr key={row[0]}>
                {row.map((cell, index) => (
                  <Td key={cell + String(index)} right={index > 0} className={cell === 'below minimum' ? 'text-fg-3' : undefined}>
                    {cell}
                  </Td>
                ))}
              </Tr>
            ))}
          </tbody>
        </DocTable>
      </Stage>
      <Cap>{LAYOUT.scalingCaption}</Cap>
    </Section>
  );
}
