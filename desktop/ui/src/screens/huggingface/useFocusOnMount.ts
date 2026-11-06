// A view that replaces another (a repository, a download) takes the focus when it appears: the
// button that was pressed to get here is gone, and a keyboard would otherwise start from the top of
// the page. The heading it lands on says where the person is.
import { useEffect, useRef, type RefObject } from 'react';

export function useFocusOnMount<T extends HTMLElement>(): RefObject<T | null> {
  const target = useRef<T>(null);
  useEffect(() => {
    target.current?.focus();
  }, []);
  return target;
}
