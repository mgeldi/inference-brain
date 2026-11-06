/// <reference types="vite/client" />

interface ImportMetaEnv {
  /** Which `IbApi` the bundle uses: `tauri` (invoke) or `fixture` (in the browser). Set by the build mode. */
  readonly VITE_IB_API: 'tauri' | 'fixture';
}

interface ImportMeta {
  readonly env: ImportMetaEnv;
}
