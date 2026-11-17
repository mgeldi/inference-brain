import { StrictMode, useMemo } from 'react';

import { FIXTURE_SENTINEL, parseFixtureOptions } from '../../api/fixtureOptions';
import { TooltipProvider } from '../../components/ui/Tooltip';
import { numberFormat } from '../../lib/intl';
import { catalogFor, localeFor, type SpecimenLang } from './copy';
import { Frame } from './frame';
import { PAGE } from './docs';
import { Rich } from './layout';
import { Accessibility } from './sections/Accessibility';
import { Colour } from './sections/Colour';
import { Content } from './sections/Content';
import { Controls } from './sections/Controls';
import { CopyLayer } from './sections/CopyLayer';
import { Data } from './sections/Data';
import { Icons } from './sections/Icons';
import { Layout } from './sections/Layout';
import { Motion } from './sections/Motion';
import { Overlays } from './sections/Overlays';
import { Principles } from './sections/Principles';
import { Space } from './sections/Space';
import { States } from './sections/States';
import { Typography } from './sections/Typography';
import { CopyContext, NumberContext } from './SpecimenContext';

/** The language the page was asked for (`?lang=en|de|xx`, the same query the fixture build reads). */
export function specimenLang(search: string): SpecimenLang {
  return parseFixtureOptions(search).lang;
}

/**
 * The design-system specimen: every component of components/ in every state, in both themes and in
 * English, German and the pseudo-locale. A dev-only page: it is reachable at `#/__specimen` in the
 * fixture build and in `vite dev`, and the production build does not contain it (the dist audit
 * looks for the fixture sentinel this page carries).
 */
export function Specimen({ lang }: { readonly lang: SpecimenLang }) {
  const copy = useMemo(() => catalogFor(lang), [lang]);
  const format = useMemo(() => {
    const locale = localeFor(lang);
    return (value: number, digits = 0): string =>
      numberFormat(locale, { minimumFractionDigits: digits, maximumFractionDigits: digits }).format(value);
  }, [lang]);
  return (
    <StrictMode>
      <CopyContext.Provider value={copy}>
        <NumberContext.Provider value={format}>
          <TooltipProvider>
            <div data-specimen={FIXTURE_SENTINEL} data-lang={lang}>
              <Frame>
                <div className="mb-2 flex items-start gap-4">
                  <div>
                    <h1 className="m-0 text-xl font-semibold">{PAGE.title}</h1>
                    <p className="mt-1 max-w-[72ch] text-fg-2">
                      <Rich>{PAGE.lede}</Rich>
                    </p>
                  </div>
                </div>
                <Principles />
                <Colour />
                <Typography />
                <Space />
                <Motion />
                <Icons />
                <States />
                <Data />
                <Controls />
                <Content />
                <Overlays />
                <Layout />
                <Accessibility />
                <CopyLayer />
              </Frame>
            </div>
          </TooltipProvider>
        </NumberContext.Provider>
      </CopyContext.Provider>
    </StrictMode>
  );
}
