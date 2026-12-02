// The namespaces the page scripts publish on window, for tsc --checkJs
// (src-tauri/frontend/jsconfig.json). Each script that publishes one is its source; type checking
// happens inside each script, so the namespaces themselves are untyped here. Not shipped.
interface Window {
  SylviaHost: any;
  SylviaState: any;
  SylviaDom: any;
}
