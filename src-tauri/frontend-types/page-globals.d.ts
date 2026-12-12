// Types for tsc --checkJs over the page scripts (src-tauri/frontend/jsconfig.json). Not shipped.

interface Window {
  // The namespaces the page scripts publish (window.SylviaState, window.SylviaDom, ...). Each
  // script is type-checked inside; across scripts the namespaces are untyped.
  [namespace: `Sylvia${string}`]: any;
  // What the desktop host, the local WebUI and a detached panel window provide.
  __TAURI__?: any;
  __TAURI_INTERNALS__?: any;
  __sylviaBrowserInvoke?: any;
  __sylviaPanelContext?: any;
  __sylviaGMBridge?: any;
}

// panel-looks.js publishes its table on globalThis, so the page and the node tests read it there.
declare var SylviaPanelLooks: any;

// A JSON object from the owner, saved storage or another page script: projections, catalogue entries,
// layouts, history messages and the like. Its fields are untyped; each script checks the ones it reads.
type JsonRecord = Record<string, any>;

// The page reads these from querySelector and querySelectorAll results, which are always the
// page's own HTML controls and panels here.
interface Element {
  dataset: DOMStringMap;
  hidden: boolean;
  disabled: boolean;
  focus(options?: FocusOptions): void;
  value: string;
  click(): void;
}
