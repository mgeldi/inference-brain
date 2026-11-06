// An error in a screen must not take the window with it: the sidebar stays, the page says what
// happened and offers a reload. A second boundary at the root catches what the shell itself
// throws, in plain words that need nothing but the language.
import { Component } from 'react';
import type { ReactNode } from 'react';

import { Button } from '../components/ui/Button';
import { EmptyState } from '../components/ui/EmptyState';
import { CircleAlert } from 'lucide-react';
import { useI18n } from '../i18n/react';
import { useApi } from './AppContext';

interface Props {
  readonly children: ReactNode;
  /** When this changes (a new page) the boundary tries its children again. */
  readonly resetKey?: string;
  /** The whole window failed, not one page. */
  readonly fatal?: boolean;
}

interface State {
  readonly failed: boolean;
  readonly key: string | undefined;
}

/** What the person sees instead of the failed part. Hooks work here: it is not the boundary itself. */
export function ErrorPanel({ fatal = false }: { readonly fatal?: boolean }) {
  const { t } = useI18n();
  const api = useApi();
  return (
    <div role="alert" className={fatal ? 'grid h-screen place-items-center bg-ground' : undefined}>
      <EmptyState
        icon={CircleAlert}
        title={t(fatal ? 'error.fatalTitle' : 'error.title')}
        description={t(fatal ? 'error.fatalBody' : 'error.body')}
        actions={
          <>
            <Button
              variant="primary"
              onClick={() => {
                window.location.reload();
              }}
            >
              {t('error.reload')}
            </Button>
            <Button
              variant="ghost"
              onClick={() => {
                void api.shell.openLogs();
              }}
            >
              {t('error.openLogs')}
            </Button>
          </>
        }
      />
    </div>
  );
}

/**
 * Catches what a screen throws. The error's own text can carry anything the screen read, so it is
 * neither shown nor kept here; the person gets the way out and the log folder.
 */
export class ErrorBoundary extends Component<Props, State> {
  override state: State = { failed: false, key: this.props.resetKey };

  static getDerivedStateFromError(): Partial<State> {
    return { failed: true };
  }

  static getDerivedStateFromProps(props: Props, state: State): Partial<State> | null {
    // A new page gets another try.
    if (props.resetKey !== state.key) return { failed: false, key: props.resetKey };
    return null;
  }

  override render(): ReactNode {
    if (this.state.failed) return <ErrorPanel fatal={this.props.fatal === true} />;
    return this.props.children;
  }
}
