// The last verdict of a model row stays while a new one is being worked out (WIN-163). While a model
// loads, the daemon serves its list for a moment without a verdict (`fit: null` from the
// supervisor's own cached document, or `unknown` from a publish whose board sample the load held
// back), and every card flickered "Not judged yet" for about a second and a half before its verdict
// came back. A row that the newest sample serves without a verdict keeps the one the sample before
// it served for the same file; a row whose file changed, and a row that never had a verdict, read
// as served. A verdict the daemon serves again replaces the kept one at once.
import type { Dashboard, ModelRow } from '../api';

/**
 * `next`, with the verdict of `previous` on each row that `next` serves without one, while a model
 * loads (`loading`: the moment the verdicts go missing). Outside a load, a list without verdicts is
 * what the daemon says (an older daemon judges nothing) and is read as served.
 */
export function withSteadyFits(next: Dashboard, previous: Dashboard | null, loading: boolean): Dashboard {
  if (previous === null || !loading) return next;
  const before = new Map(previous.models.models.map((row) => [row.key, row]));
  const models = next.models.models.map((row) => {
    const last = before.get(row.key);
    if (judged(row) || last === undefined || !judged(last) || !sameFile(row, last)) return row;
    return { ...row, fit: last.fit };
  });
  if (models.every((row, index) => row === next.models.models[index])) return next;
  // the machine the carried verdicts were judged against, when the new sample names none
  return {
    ...next,
    models: { ...next.models, models, fit_machine: next.models.fit_machine ?? previous.models.fit_machine },
    fit_machine: next.fit_machine ?? previous.fit_machine,
  };
}

/** Whether the row carries a verdict: a `fit` whose verdict is a word and not `unknown`. */
function judged(row: ModelRow): boolean {
  return row.fit !== null && row.fit.verdict !== 'unknown';
}

/** Whether two samples of a row are of the same model file. */
function sameFile(row: ModelRow, last: ModelRow): boolean {
  return row.file === last.file && row.artifact_bytes === last.artifact_bytes && row.availability === last.availability;
}
