// Every way to report a problem leads to the one issue page.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

test('the page, the browser sign-in, the recovery page, the desktop host and the owner give one address', () => {
  for (const file of ['src-tauri/frontend/problem-report.js', 'src-tauri/frontend/webui-bridge.js',
    'src-tauri/frontend/webui-login.html', 'src-tauri/frontend/update-recovery.html', 'src-tauri/src/startup.rs',
    'crates/sylvia-owner/src/problem_report.rs']) {
    const text = fs.readFileSync(path.join(__dirname, '..', file), 'utf8');
    const addresses = new Set(text.match(/https:\/\/github\.com\/[^\s"'<`]*issues[^\s"'<`]*/g));
    assert.deepEqual([...addresses], ['https://github.com/pneuma-io/sylvia-gm/issues/new'], file);
  }
});
