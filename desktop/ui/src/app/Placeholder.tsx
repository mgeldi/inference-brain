// What a screen shows until its own step of the desktop app arrives: the page title where the page
// head will be, and one honest sentence. A screen replaces this by changing its route element.
import { EmptyState } from '../components/ui/EmptyState';
import { useI18n } from '../i18n/react';
import type { PageInfo } from './routes';

/** A page with nothing in it yet. `title` overrides the page's name (a model page names its model). */
export function Placeholder({ page, title }: { readonly page: PageInfo; readonly title?: string }) {
  const { t, dynamic } = useI18n();
  return (
    <div className="ib-page-frame pt-(--ib-content-pad-top) pb-12">
      <h1 className="m-0 text-xl font-semibold">{title ?? dynamic(page.title)}</h1>
      <EmptyState className="mt-6" icon={page.icon} title={t('placeholder.title')} description={t('placeholder.body')} />
    </div>
  );
}
