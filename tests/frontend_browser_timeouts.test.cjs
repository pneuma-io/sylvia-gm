// The browser tests' shared timeouts: page loads and waits are bounded, generously.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const { WAIT_TIMEOUT_MS, TEST_TIMEOUT_MS, loadTolerant } = require('./browser_timeouts.cjs');

test('a page gets the shared timeout for page loads, actions and waits', () => {
  const set = {};
  const page = {
    setDefaultNavigationTimeout(ms) { set.navigation = ms; },
    setDefaultTimeout(ms) { set.wait = ms; },
  };
  assert.equal(loadTolerant(page), page);
  assert.deepEqual(set, { navigation: WAIT_TIMEOUT_MS, wait: WAIT_TIMEOUT_MS });
  // A hang still fails: both bounds are finite, and a stuck wait fails well inside a test's time.
  assert.deepEqual([WAIT_TIMEOUT_MS, TEST_TIMEOUT_MS], [30_000, 90_000]);
  assert.ok(3 * WAIT_TIMEOUT_MS <= TEST_TIMEOUT_MS);
});
