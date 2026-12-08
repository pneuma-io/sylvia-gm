'use strict';
// How long the browser-driven tests wait: long enough for a check machine under load, bounded so
// that a page that really hangs fails its test.
//
// A page load and every action or wait get Playwright's own default, 30 s
// (https://playwright.dev/docs/api/class-page#page-set-default-timeout). The test pages are local
// and routed, so each wait is on the machine, never a network, and a hung page fails at its first
// stuck wait. A test that checks something happens quickly gives that wait its own `{ timeout }`.
//
// A whole test gets 90 s: Playwright Test's 30 s test timeout
// (https://playwright.dev/docs/test-timeouts), tripled as its `test.slow()` does for slow
// environments (https://playwright.dev/docs/api/class-test#test-slow). It only stops a test whose
// many steps are each slower on a busy machine from failing. A test that needs longer gives its
// own, larger `{ timeout }`.

const WAIT_TIMEOUT_MS = 30_000;
const TEST_TIMEOUT_MS = 90_000;

/** Give `page` the shared timeout for page loads, actions and waits; returns it. */
function loadTolerant(page) {
  page.setDefaultNavigationTimeout(WAIT_TIMEOUT_MS);
  page.setDefaultTimeout(WAIT_TIMEOUT_MS);
  return page;
}

module.exports = { WAIT_TIMEOUT_MS, TEST_TIMEOUT_MS, loadTolerant };
