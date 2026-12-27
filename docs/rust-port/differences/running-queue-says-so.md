# While queued actions run, the page says so until they have run

- Part: Playing
- Why: after Execute, the late answer to an earlier preview replaced the line under the map that said Sylvia was at work, and the queue said "Not run yet" the whole time. A move that took long to work out looked as if nothing was happening.
- Test: `tests/frontend_backend_map_preview.test.cjs`, "a preview still being checked says why while Sylvia is busy instead of looking stuck"; `tests/frontend_shell_layout.browser.cjs`, "queue badge truth and reveal, initial framing, map overview and preview-only language".

The line under the map keeps "Sylvia is running your queued actions." until they have run. The queue says "Running now", marks the step it has reached, and the sign at the top says "running" (`src-tauri/frontend/tactical-map.js`, `action-queue.js`, `shell.js`).
