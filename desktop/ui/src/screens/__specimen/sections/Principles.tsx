import { PRINCIPLES } from '../docs';
import { Section } from '../layout';
import { sectionOf } from './sectionOf';

export function Principles() {
  const section = sectionOf('principles');
  return (
    <Section {...section}>
      <div className="grid grid-cols-2 gap-x-10 max-[899px]:grid-cols-1">
        {PRINCIPLES.map((principle) => (
          <div key={principle.title} className="border-t border-line py-3.5">
            <b className="mb-0.5 block font-semibold">{principle.title}</b>
            <p className="m-0 text-fg-2">{principle.text}</p>
          </div>
        ))}
      </div>
    </Section>
  );
}
