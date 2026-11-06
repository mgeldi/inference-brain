import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';

import { App } from './app/App';
import { reportFirstPaint } from './app/firstPaint';
import { createApi } from './api';
import './styles/globals.css';

const container = document.getElementById('root');
if (container === null) {
  throw new Error('index.html has no #root element');
}
const root = createRoot(container);

async function start(): Promise<void> {
  // The API the screens take. In the fixture build this also marks the page as sample data and
  // puts the fixture on `window.ibFixture` for the browser specs.
  const api = await createApi();
  root.render(
    <StrictMode>
      <App api={api} />
    </StrictMode>,
  );
  // The shell's first-paint watchdog waits for this; if the report cannot be sent there is nobody
  // to tell, and the watchdog's own notification is the right outcome.
  reportFirstPaint(api).catch(() => undefined);
}

void start();
