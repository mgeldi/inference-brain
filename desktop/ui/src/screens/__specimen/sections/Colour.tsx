import type { ReactNode } from 'react';

import { contrastRatio } from '../../../lib/contrast';
import { cn } from '../../../lib/cn';
import { COLOR_GROUPS } from '../colors';
import { COLOUR } from '../docs';
import { Code, DocTable, GroupTr, Section, Stage, Td, Th, Tr } from '../layout';
import { sectionOf } from './sectionOf';

function Mini({ value, on }: { readonly value: string; readonly on: 'dark' | 'light' }) {
  return (
    <span
      className={cn(
        'relative inline-block size-3.5 overflow-hidden rounded-[3px] align-middle',
        on === 'dark' ? 'bg-[#0F1012] shadow-[inset_0_0_0_1px_#2A2B30]' : 'bg-white shadow-[inset_0_0_0_1px_#DCDCE1]',
      )}
    >
      <i className="absolute inset-[3px] rounded-[2px]" style={{ background: value }} />
    </span>
  );
}

const SURFACES = ['--ib-ground', '--ib-panel', '--ib-surface', '--ib-surface-2', '--ib-field'] as const;
const TEXT_TOKENS = ['--ib-fg', '--ib-fg-2', '--ib-fg-3', '--ib-iris', '--ib-good-fg', '--ib-warn-fg', '--ib-bad-fg'] as const;

function lookup(token: string, theme: 'dark' | 'light'): string {
  for (const group of COLOR_GROUPS) {
    const row = group.rows.find((entry) => entry.token === token);
    if (row !== undefined) return row[theme];
  }
  return '';
}

function ContrastRows({ theme, title }: { readonly theme: 'dark' | 'light'; readonly title: string }) {
  return (
    <>
      <GroupTr span={6}>{title}</GroupTr>
      {TEXT_TOKENS.map((token) => (
        <Tr key={token}>
          <Td>
            <Code>{token}</Code>
          </Td>
          {SURFACES.map((surface) => {
            const ratio = contrastRatio(lookup(token, theme), lookup(surface, theme));
            return (
              <Td key={surface} right>
                {ratio === null ? null : ratio.toFixed(2)}
              </Td>
            );
          })}
        </Tr>
      ))}
    </>
  );
}

export function Colour() {
  const section = sectionOf('colour');
  const [live, token, dark, light, role] = COLOUR.tableHead;
  const [textToken, ...surfaceHeads] = COLOUR.contrastHead;
  return (
    <Section {...section}>
      <Stage flush>
        <DocTable>
          <thead>
            <tr>
              <Th className="w-14">{live}</Th>
              <Th>{token}</Th>
              <Th>{dark}</Th>
              <Th>{light}</Th>
              <Th>{role}</Th>
            </tr>
          </thead>
          <tbody>
            {COLOR_GROUPS.map((group) => (
              <GroupRows key={group.title} title={group.title}>
                {group.rows.map((row) => (
                  <Tr key={row.token}>
                    <Td>
                      <span
                        className="inline-block h-5 w-7 rounded-sm align-middle shadow-[inset_0_0_0_1px_var(--ib-line-strong)]"
                        style={{ background: `var(${row.token})` }}
                      />
                    </Td>
                    <Td>
                      <Code>{row.token}</Code>
                    </Td>
                    <Td>
                      <span className="inline-flex items-center gap-2 whitespace-nowrap">
                        <Mini value={row.dark} on="dark" />
                        <Code>{row.dark}</Code>
                      </span>
                    </Td>
                    <Td>
                      <span className="inline-flex items-center gap-2 whitespace-nowrap">
                        <Mini value={row.light} on="light" />
                        <Code>{row.light}</Code>
                      </span>
                    </Td>
                    <Td note>{row.role}</Td>
                  </Tr>
                ))}
              </GroupRows>
            ))}
          </tbody>
        </DocTable>
      </Stage>
      <div className="mt-8 mb-3 flex flex-wrap items-baseline gap-x-3">
        <h3 className="m-0 flex-none text-sm font-semibold">{COLOUR.contrastTitle}</h3>
        <p className="m-0 text-xs text-fg-3">{COLOUR.contrastNote}</p>
      </div>
      <Stage flush>
        <DocTable>
          <thead>
            <tr>
              <Th>{textToken}</Th>
              {surfaceHeads.map((head) => (
                <Th key={head} right>
                  {head}
                </Th>
              ))}
            </tr>
          </thead>
          <tbody>
            <ContrastRows theme="dark" title={dark} />
            <ContrastRows theme="light" title={light} />
          </tbody>
        </DocTable>
      </Stage>
    </Section>
  );
}

function GroupRows({ title, children }: { readonly title: string; readonly children: ReactNode }) {
  return (
    <>
      <GroupTr span={5}>{title}</GroupTr>
      {children}
    </>
  );
}
