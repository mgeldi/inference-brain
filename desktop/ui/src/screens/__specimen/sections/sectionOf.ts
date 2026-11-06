import { SECTIONS, type DocSection } from '../docs';

/** The documentation entry of a section; a missing id is a programming error caught by the first render. */
export function sectionOf(id: string): DocSection {
  const found = SECTIONS.find((section) => section.id === id);
  if (found === undefined) throw new Error(`the specimen has no section ${id}`);
  return found;
}
