// The setup's last step names the model it set up. An app's request can switch the port to another
// model while the setup's first start loads (WIN-221); the step then says that the model it set up
// was stopped, instead of reading "<other model> is running" as if that one had been set up.
import type { ModelRow } from '../../api';

/**
 * The name of the model the setup is about when another model runs in its place, or `null` when it
 * runs, when nothing runs, or when the setup names no model.
 */
export function displacedSetup(rows: readonly ModelRow[], setUpKey: string | null, runningKey: string | null): string | null {
  if (setUpKey === null || runningKey === null || runningKey === setUpKey) return null;
  const row = rows.find((candidate) => candidate.key === setUpKey);
  return row === undefined || row.display_name === '' ? setUpKey : row.display_name;
}
