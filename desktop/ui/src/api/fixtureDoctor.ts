// The configuration check of the fixture build: what `ProductAction::Preflight` stores in the snapshot's
// `doctor` and how its job ends. The product service stores the report before it answers, and a report that
// finds something is a failed job whose error is the doctor's output; the fixture does the same. The report
// is the invented machine's: two checks that pass and one that needs a fix, whatever the scenario (a catalog
// with no model is the service's own one-line report). Fixture-only: nothing here is in the production bundle.
import type { ProductAction, ProductSnapshot } from './types';

type Report = NonNullable<ProductSnapshot['doctor']>;

/** The model the invented report finds a fault in: an engine it needs is not installed. */
export const FIXTURE_FIX_MODEL = 'fjord-120b';
export const FIXTURE_FIX_DETAIL = 'backend runtime `vllm` is not installed; install or adopt it under Engines';

/** The service's report for a catalog that holds no model yet. */
function unconfigured(): Report {
  const detail = 'Add at least one model before checking or starting a runtime.';
  return { valid: false, checks: [{ name: 'model catalog', passed: false, detail }], output: 'No model is configured yet.', issues: [] };
}

/**
 * `?doctor=validation`: the strict check's answer on a machine where a file or an engine is missing.
 * The real service stores one check whose detail is the doctor's whole sentence
 * (`product::service::preflight` over `doctor::DoctorError::Validation`) **and** the same findings as
 * rows, each with the reason's stable code (`doctor::codes`), so that a German page words them in
 * German; the window reads the rows (`screens/settings/doctor.ts`). The fixture writes the same
 * shape, over the first three rows of the scenario's own catalog, so the rows and their count line
 * can be read in a headless run. A row the scenario marks `artifact_available: false` in its saved
 * fields fails the way a launch fails when the weights are gone (`ArtifactError::ModelMissing`:
 * "requires a model file: <path>", code `model_file_missing`), the row the diagnostics offers to
 * archive (D2); any other row fails on its engine (`LaunchError::ExecutableMissing`, code
 * `executable_missing`).
 */
function validationReport(product: ProductSnapshot): Report {
  const issues = product.catalog.models.slice(0, 3).map((row) =>
    row.fields.artifact_available === false
      ? { model: row.key, code: 'model_file_missing', path: row.artifact, text: `model \`${row.key}\` requires a model file: ${row.artifact}` }
      : {
          model: row.key,
          code: 'executable_missing',
          path: `${product.paths.runtimes}/${row.backend}/server`,
          text: `model \`${row.key}\` backend executable missing or not executable: ${product.paths.runtimes}/${row.backend}/server`,
        },
  );
  const output = `error: doctor validation failed: ${issues.map((issue) => `${issue.model}: ${issue.text}`).join('; ')}`;
  return { valid: false, checks: [{ name: 'catalog', passed: false, detail: output }], output, issues };
}

/** The fixture's own query string: `?doctor=validation` asks the strict check for that answer. Read where the fixture runs: a suite in Node has no page. */
function doctorOption(): string | null {
  const search = typeof location === 'undefined' ? '' : location.search;
  return new URLSearchParams(search).get('doctor');
}

function reportOf(product: ProductSnapshot, strict: boolean): Report {
  if (!product.catalog.configured) return unconfigured();
  if (strict && doctorOption() === 'validation') return validationReport(product);
  const models = product.catalog.models.length;
  return {
    valid: false,
    checks: [
      { name: 'catalog', passed: true, detail: strict ? `catalog loaded, ${String(models)} models checked strictly` : `catalog loaded, ${String(models)} models` },
      { name: 'inventory', passed: true, detail: 'engines and model files found' },
      { name: `model ${FIXTURE_FIX_MODEL}`, passed: false, detail: FIXTURE_FIX_DETAIL },
    ],
    output: FIXTURE_FIX_DETAIL,
    issues: [],
  };
}

export interface DoctorEffect {
  readonly product: ProductSnapshot;
  readonly result: unknown;
  readonly error: string | null;
}

/** The snapshot after a check, and how its job ends: a report that finds something fails the job with the doctor's output. */
export function doctorEffect(product: ProductSnapshot, action: Extract<ProductAction, { action: 'preflight' }>): DoctorEffect {
  const report = reportOf(product, action.strict);
  return { product: { ...product, doctor: report }, result: report.valid ? report : null, error: report.valid ? null : report.output };
}
