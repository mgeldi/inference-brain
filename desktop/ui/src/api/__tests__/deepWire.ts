// The comparison the wire tests of the tolerant readers share: every key and every value that Rust wrote
// must arrive unchanged through the reader. A tolerant reader gives a missing number the value 0 or null and a
// word it does not know the word `unknown`, so a key renamed on either side would otherwise pass unseen.

/**
 * Appends to `found` where `read` differs from `written`: a value that changed, a list that changed length,
 * a key the reader dropped, and a key the reader made up that Rust does not write. `leftOutWhenEmpty` names the
 * keys Rust leaves out of the document when empty (`skip_serializing_if`), which the reader gives a default.
 */
export function differences(path: string, written: unknown, read: unknown, found: string[], leftOutWhenEmpty: ReadonlySet<string>): void {
  if (written === null || typeof written !== 'object') {
    if (written !== read) found.push(`${path}: written ${JSON.stringify(written)}, read ${JSON.stringify(read)}`);
    return;
  }
  if (Array.isArray(written)) {
    if (!Array.isArray(read) || read.length !== written.length) found.push(`${path}: the list is not the same length`);
    else written.forEach((item: unknown, index) => { differences(`${path}[${String(index)}]`, item, read[index], found, leftOutWhenEmpty); });
    return;
  }
  const source = written as Record<string, unknown>;
  const target = (read ?? {}) as Record<string, unknown>;
  for (const key of Object.keys(source)) {
    if (key in target) differences(`${path}.${key}`, source[key], target[key], found, leftOutWhenEmpty);
    else found.push(`${path}.${key}: dropped by the reader`);
  }
  for (const key of Object.keys(target)) {
    if (!(key in source) && !leftOutWhenEmpty.has(key)) found.push(`${path}.${key}: read, but Rust does not write it`);
  }
}
