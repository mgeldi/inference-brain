import tailwindcss from '@tailwindcss/vite';
import react from '@vitejs/plugin-react';
import { defineConfig } from 'vite';

// `vite build --mode fixture` is the fixture build: it picks the in-browser API (VITE_IB_API) and
// is what the Playwright run serves. The production build never carries fixture code.
export default defineConfig(({ mode }) => ({
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  server: { port: 1420, strictPort: true, host: '127.0.0.1' },
  preview: { port: 4173, strictPort: true, host: '127.0.0.1' },
  build: {
    // WebKitGTK and WKWebView from Safari 16.4 (what Tailwind 4 needs), WebView2 from Chromium 111.
    target: ['safari16.4', 'chrome111'],
    // Fonts must stay files: the CSP allows font-src 'self' and no data: URIs.
    assetsInlineLimit: 0,
    sourcemap: false,
  },
  define: {
    'import.meta.env.VITE_IB_API': JSON.stringify(mode === 'fixture' ? 'fixture' : 'tauri'),
  },
}));
