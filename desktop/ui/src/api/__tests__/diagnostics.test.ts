import { describe, expect, it } from 'vitest';

import {
  DIAGNOSTICS_NOTICE,
  DiagnosticsManifestSchema,
  DiagnosticsResultSchema,
  LOGS_BY_DEFAULT,
  REQUEST_HISTORY_BY_DEFAULT,
  exportDiagnosticsAction,
} from '../diagnostics';

describe('the diagnostic package action', () => {
  it('asks for neither the logs nor the request history unless the person chose them', () => {
    expect(LOGS_BY_DEFAULT).toBe(false);
    expect(REQUEST_HISTORY_BY_DEFAULT).toBe(false);
    expect(exportDiagnosticsAction('/tmp/d.zip')).toEqual({
      action: 'export_diagnostics',
      destination: '/tmp/d.zip',
      include_request_history: false,
      include_logs: false,
    });
  });

  it('carries each choice on its own', () => {
    expect(exportDiagnosticsAction('d.zip', { logs: true })).toMatchObject({
      include_logs: true,
      include_request_history: false,
    });
    expect(exportDiagnosticsAction('d.zip', { requestHistory: true })).toMatchObject({
      include_logs: false,
      include_request_history: true,
    });
  });
});

describe('what the package says about itself', () => {
  it('reads the manifest with its notice and its limits', () => {
    const manifest = DiagnosticsManifestSchema.parse({
      package: 'inference-brain diagnostics',
      schema: 2,
      request_history: false,
      logs: true,
      entries: ['manifest.json', 'logs/model.log'],
      notice: DIAGNOSTICS_NOTICE,
      redacted: ['values of fields whose names suggest a secret'],
      not_covered: ['a secret written in prose'],
    });
    expect(manifest.logs).toBe(true);
    expect(manifest.notice).toContain('best-effort');
    expect(manifest.not_covered).toHaveLength(1);
  });

  it('never calls the redaction a guarantee', () => {
    expect(DIAGNOSTICS_NOTICE).toMatch(/best-effort/);
    expect(DIAGNOSTICS_NOTICE).toMatch(/Review the package before you share it/);
    expect(DIAGNOSTICS_NOTICE.toLowerCase()).not.toContain('secrets are removed');
  });

  it('reads the job result with the logs flag, and a result of an older build as no logs', () => {
    const result = DiagnosticsResultSchema.parse({
      destination: '/tmp/d.zip',
      entries: ['manifest.json'],
      bytes: 12,
      request_history: false,
      logs: true,
    });
    expect(result.logs).toBe(true);
    expect(DiagnosticsResultSchema.parse({ destination: 'd.zip' }).logs).toBe(false);
  });
});
