// @ts-check
/* Saturating counters, one timer and one IPC in flight. No event objects are retained. */
(() => {
  'use strict';
  let initialized = false;
  // Each kind of fault the page counts, as Sylvia records it.
  const categories = ['renderer_error', 'renderer_rejection', 'panel_options_unread'];
  const counts = categories.map(() => 0);
  let schedule = () => {};
  /** @param {string} category */
  const record = (category) => {
    const index = categories.indexOf(category);
    counts[index] = Math.min(65535, counts[index] + 1);
    schedule();
  };
  window.SylviaLocalDiagnostics = {
    record,
    /** @param {{ record_local_fault: (category: string, delta: number) => unknown }} bridge */
    init(bridge) {
      if (initialized || typeof bridge.record_local_fault !== 'function') return;
      initialized = true;
      let inFlight = false;
      let scheduled = false;
      let nextCategory = 0;
      let delay = 1000;

      schedule = () => {
        if (inFlight || scheduled || !counts.some((count) => count > 0)) return;
        scheduled = true;
        window.setTimeout(drain, delay);
      };

      /** @param {boolean} success */
      function settled(success) {
        inFlight = false;
        // Failed/uncertain batches are dropped, never replayed into possibly committed counts.
        delay = success ? 1000 : 30000;
        schedule();
      }

      function drain() {
        scheduled = false;
        // Each kind takes its turn, so a storm of one never holds back another.
        const turns = categories.map((_, step) => (nextCategory + step) % categories.length);
        const index = turns.find((at) => counts[at] > 0);
        if (index === undefined) return;
        const delta = counts[index];
        counts[index] = 0;
        nextCategory = (index + 1) % categories.length;
        inFlight = true;
        try {
          // An unresolved request stays the sole request, even across further event storms.
          void Promise.resolve(bridge.record_local_fault(categories[index], delta)).then(
            () => settled(true),
            () => settled(false),
          );
        } catch {
          settled(false);
        }
      }

      window.addEventListener('error', () => record('renderer_error'));
      window.addEventListener('unhandledrejection', () => record('renderer_rejection'));
      schedule();
    },
  };
})();
