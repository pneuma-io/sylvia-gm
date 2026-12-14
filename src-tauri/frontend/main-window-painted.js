// @ts-check
/* Sylvia GM — tells the desktop host when the main window's page has painted its first frame, so the
   native "Starting Sylvia…" window (src/splash) closes only once there is something on screen to
   take its place. Loaded by every page the main window opens on: app.html and update-recovery.html.

   Desktop only: it uses the desktop host's own transport, so the WebUI (which has no starting
   window) never sends it. Sent once per page load; the host ignores anything after the first. */
(() => {
  'use strict';
  const page = /** @type {any} */ (window);
  const internals = page.__TAURI_INTERNALS__?.invoke;
  if (typeof internals !== 'function' || !page.SylviaHost) return;
  const invoke = page.SylviaHost.using(internals);

  let sent = false;
  const send = () => {
    if (sent) return;
    sent = true;
    // Nothing to do if the host can't take it: it closes the starting window on its own.
    Promise.resolve(invoke('main_window_painted')).catch(() => {});
  };
  // A frame is drawn by the time the second animation frame starts.
  const afterFirstFrame = () => requestAnimationFrame(() => requestAnimationFrame(send));
  const whenVisible = () => {
    if (document.visibilityState === 'visible') {
      afterFirstFrame();
      return;
    }
    // The window is shown once the page has loaded; a hidden page paints nothing.
    const onVisible = () => {
      if (document.visibilityState !== 'visible') return;
      document.removeEventListener('visibilitychange', onVisible);
      afterFirstFrame();
    };
    document.addEventListener('visibilitychange', onVisible);
  };
  if (document.readyState === 'complete') whenVisible();
  else window.addEventListener('load', whenVisible, { once: true });
})();
