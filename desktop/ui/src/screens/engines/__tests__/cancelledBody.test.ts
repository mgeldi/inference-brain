import { describe, expect, it } from 'vitest';

import type { InstallPlan } from '../../../api';
import { sourceBuildPlan } from '../../../api/fixtureSourceBuild';
import { strataPlan } from '../../../api/fixtureStrataInstall';
import { createI18n } from '../../../i18n';
import { cancelledBody } from '../plan';

// The toast of a cancelled install says what a new try does. A download keeps its bytes; a build from
// source keeps nothing (its verified parts left the cache when they were unpacked, and what was
// compiled went with the staging folder), so the same sentence would promise what is not there.

const archive: InstallPlan = { ...strataPlan('strata-0.9.2', '0.9.2', 'cuda13'), source: { kind: 'archive', url: 'https://one.example/a.tar.gz' } };

describe('the sentence under "Install of {engine} cancelled"', () => {
  it('says that nothing was kept for a build from source', () => {
    expect(cancelledBody(sourceBuildPlan('edge0-0.3.0', 'edge0', '0.3.0'))).toBe('engines.toast.installCancelledBuildBody');
    expect(cancelledBody(sourceBuildPlan('ninfer-64d10fb', 'ninfer', '64d10fb'))).toBe('engines.toast.installCancelledBuildBody');
  });

  it('keeps the sentence of a download for an archive and for several archives', () => {
    expect(cancelledBody(archive)).toBe('engines.toast.installCancelledBody');
    expect(cancelledBody(strataPlan('strata-0.9.2', '0.9.2', 'cuda13'))).toBe('engines.toast.installCancelledBody');
  });

  it('is worded in both languages, and the build one does not promise a continuation', () => {
    const english = createI18n('en');
    const german = createI18n('de');
    expect(english.t('engines.toast.installCancelledBody')).toBe('What was downloaded is kept. A new try continues where it stopped.');
    expect(english.t('engines.toast.installCancelledBuildBody')).toBe('Nothing was kept. A new try downloads the source again and builds from the start.');
    expect(german.t('engines.toast.installCancelledBuildBody')).toBe('Es bleibt nichts erhalten. Ein neuer Versuch lädt den Quellcode erneut herunter und baut von vorn.');
  });
});
