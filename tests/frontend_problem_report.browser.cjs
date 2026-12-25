// "Report a problem" in the real page with a stand-in owner: from Settings, from an error's line and
// from the story's cards, at a desktop's and a phone's width. The owner's own report is tested in
// crates/sylvia-owner/tests/problem_report.rs.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { FRONTEND, frontendFile, scripts } = require('./frontend_sources.cjs');

const ISSUES = 'https://github.com/pneuma-io/sylvia-gm/issues/new';
const REPORT = [
  'Sylvia GM problem report',
  'Version: 0.5.0',
  'System: windows 10 0 26300',
  'Ruleset: a ruleset you added 1.4.0',
  'Service: a custom service (custom address)',
  'Model: a model whose name isn’t shown',
  '',
  'Recent errors, newest first',
  '1. 25 Dec 2026 10:27 UTC, count 1',
  '   While: command_completed submit_session_input',
  '   Message: Your message was saved. The provider rejected the request.',
  '   Source: crates/sylvia-provider/src/reply.rs:156',
  '<b>not markup</b>',
].join('\n');
const SIZES = { desktop: { width: 1365, height: 900 }, phone: { width: 390, height: 844 } };

let browser;
test.before(async () => {
  browser = await chromium.launch({ headless: true, channel: process.platform === 'win32' ? 'msedge' : undefined });
});
test.after(() => browser.close());

// The page with a stand-in owner. `long`: a report too long for a link. `desktop`: the owner opens
// the player's browser; without it the page is the browser page and opens the address itself.
async function open(t, { size = SIZES.desktop, long = false, desktop = true } = {}) {
  const context = await browser.newContext({ viewport: size });
  t.after(() => context.close());
  await context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin: 'https://sylvia-report.test' });
  const page = await context.newPage();
  const outside = [], errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('**/*', async (route) => {
    const url = new URL(route.request().url());
    if (url.origin !== 'https://sylvia-report.test') {
      outside.push(url.href);
      return route.abort();
    }
    const name = url.pathname.slice(1) || 'app.html';
    if (/\.(png|webp|svg|woff2)$/.test(name) && !name.includes('..')) {
      return route.fulfill({ path: path.join(FRONTEND, decodeURIComponent(name)) }).catch(() => route.abort());
    }
    if (name !== 'app.html' && !name.endsWith('.css') && !scripts().includes(name)) return route.abort();
    const body = frontendFile(name, {
      init: false,
      expose: { reportTest: ['state', 'openSettings', 'setInlineStatus', 'toolResultMarkup', 'friendlyCommandError',
        'actionOutcomeMarkup', 'wireControls', 'showSessionView', 'dispatchPanelWindowRequest'] },
    });
    await route.fulfill({ body, contentType: name.endsWith('.js') ? 'text/javascript'
      : name.endsWith('.css') ? 'text/css' : 'text/html' });
  });
  await page.goto('https://sylvia-report.test/');
  await page.evaluate(([text, issues, tooLong, onDesktop]) => {
    const api = window.reportTest;
    window.asked = [];
    window.opened = [];
    window.open = (address, target, features) => { window.opened.push([address, target, features]); return null; };
    api.state.bridge = {
      async problem_report(error) {
        window.asked.push(error);
        if (window.ownerStopped) throw new Error('The owner has stopped');
        return { report_id: `report-${window.asked.length}`, text, filled: !tooLong,
          issue_page: tooLong ? issues : `${issues}?body=${encodeURIComponent(text)}` };
      },
      ...(onDesktop ? { async open_issue_page(id) { window.opened.push(id); return { opened: !window.noBrowser }; } } : {}),
    };
    window.SylviaProblemReport.init(api.state.bridge, () => ({ campaignId: 'campaign', sessionId: 'session' }));
    api.wireControls();
    document.getElementById('connecting-overlay').style.display = 'none';
  }, [REPORT, ISSUES, long, desktop]);
  return { page, outside, errors, asked: () => page.evaluate(() => window.asked),
    opened: () => page.evaluate(() => window.opened),
    status: page.locator('#problem-report-status'), box: page.locator('#problem-report-text'),
    press: (name) => page.locator('#problem-report-dialog').getByRole('button', { name }).click() };
}

async function picture(page, name) {
  const folder = process.env.SYLVIA_REPORT_EVIDENCE;
  if (!folder) return;
  fs.mkdirSync(folder, { recursive: true });
  await page.screenshot({ animations: 'disabled', path: path.join(folder, `${name}.png`) });
}

for (const [width, size] of Object.entries(SIZES)) {
  test(`Settings shows the whole report before anything leaves the app, and copies it (${width})`, async (t) => {
    const f = await open(t, { size });
    await f.page.evaluate(() => window.reportTest.openSettings('about'));
    const button = f.page.locator('#settings-problem-report-btn');
    await button.scrollIntoViewIfNeeded();
    await picture(f.page, `settings-${width}`);
    await button.click();
    await f.page.waitForFunction(() => document.getElementById('problem-report-text').textContent);
    assert.equal(await f.box.textContent(), REPORT);
    assert.equal(await f.box.locator('b').count(), 0);
    assert.match(await f.page.locator('#problem-report-dialog').textContent(),
      /This is everything in the report\. It has no story text, no character, campaign or setting names, and no keys\.\s+Nothing is sent unless you choose to\./);
    assert.deepEqual(await f.asked(), [{ campaignId: 'campaign', sessionId: 'session', message: null, shownAt: null }]);
    assert.deepEqual(await f.opened(), []);
    // Every part of the dialog is on the screen, and nothing needs sideways scrolling.
    for (const name of ['Close', 'Open a GitHub issue', 'Copy report']) {
      const place = await f.page.locator('#problem-report-dialog').getByRole('button', { name }).boundingBox();
      assert.ok(place.x >= 0 && place.x + place.width <= size.width && place.y + place.height <= size.height, name);
    }
    assert.ok(await f.box.evaluate((box) => box.scrollWidth <= box.clientWidth));
    await picture(f.page, `report-${width}`);
    await f.press('Copy report');
    await f.page.waitForFunction(() => document.getElementById('problem-report-status').textContent === 'Copied.');
    assert.equal((await f.page.evaluate(() => navigator.clipboard.readText())).replace(/\r\n/g, '\n'), REPORT);
    await f.press('Close');
    // The browser reports a closed dialog a moment later.
    await f.page.waitForFunction(() => !document.getElementById('problem-report-text').textContent);
    assert.deepEqual(f.outside, []);
    assert.deepEqual(f.errors, []);
  });

  test(`a failure and a refusal carry the link beside their words (${width})`, async (t) => {
    const f = await open(t, { size });
    await f.page.evaluate(() => {
      const api = window.reportTest;
      document.getElementById('session-frame').style.display = 'flex';
      api.showSessionView();
      const failed = { tool_name: 'advance', result: { status: 'failed', message: 'PRIVATE failed words' } };
      const refused = { tool_name: 'advance', result: { status: 'rejected', message: 'PRIVATE refused words' } };
      document.getElementById('chronology').innerHTML =
        api.toolResultMarkup(failed, ' id="failed-card"') + api.toolResultMarkup(refused, ' id="refused-card"') +
        api.actionOutcomeMarkup({ committed: [], unconfirmed: [{ label: 'Dash' }],
          refused: { steps: [{ label: 'Move' }], reason: 'That space is taken.' } }, ' id="outcomes"', 'session');
      api.setInlineStatus(api.friendlyCommandError('Message could not be sent',
        new Error('provider_failed: The provider did not answer in time.')));
    });
    const line = f.page.locator('#session-status-text');
    // The line's own text is the error's; the link's words are drawn from its label.
    assert.equal(await line.textContent(), 'Message could not be sent: The provider did not answer in time.');
    const link = (place) => f.page.locator(place).getByRole('button', { name: 'Report a problem' });
    assert.equal(await link('#failed-card').isVisible(), true);
    assert.equal(await link('#refused-card').isVisible(), true);
    assert.equal(await link('[data-action-outcome="unconfirmed"]').isVisible(), true);
    assert.equal(await link('[data-action-outcome="refused"]').isVisible(), true);
    // What the owner said and the page did not show stays out of the page.
    assert.equal((await f.page.content()).includes('PRIVATE'), false);
    await picture(f.page, `errors-${width}`);
    await link('#refused-card').click();
    await f.page.waitForFunction(() => document.getElementById('problem-report-text').textContent);
    await f.press('Close');
    await f.page.waitForFunction(() => !document.getElementById('problem-report-text').textContent);
    await link('#session-status-text').click();
    await f.page.waitForFunction(() => document.getElementById('problem-report-text').textContent);
    const asked = await f.asked();
    assert.equal(asked[0].message, 'PRIVATE refused words');
    assert.match(asked[0].shownAt, /^result-cards\.js:\d+$/);
    assert.equal(asked[1].message, 'The provider did not answer in time.');
    assert.deepEqual(f.errors, []);
  });
}

test('the GitHub button opens only the report on screen, in the player’s own browser', async (t) => {
  const desktop = await open(t);
  await desktop.page.evaluate(() => window.SylviaProblemReport.open());
  await desktop.press('Open a GitHub issue');
  assert.deepEqual(await desktop.opened(), ['report-1']);
  await desktop.page.evaluate(() => { window.noBrowser = true; });
  await desktop.press('Open a GitHub issue');
  await desktop.page.waitForFunction(() => /Could not open your browser/.test(document.getElementById('problem-report-status').textContent));

  const web = await open(t, { desktop: false });
  await web.page.evaluate(() => window.SylviaProblemReport.open());
  await web.press('Open a GitHub issue');
  const [[address, target, features]] = await web.opened();
  assert.equal(address.startsWith(`${ISSUES}?body=`), true);
  assert.equal(new URL(address).searchParams.get('body'), await web.box.textContent());
  assert.deepEqual([target, features], ['_blank', 'noopener,noreferrer']);
});

test('a report too long for a link is copied, and the empty issue page opens', async (t) => {
  const f = await open(t, { long: true, desktop: false });
  await f.page.evaluate(() => window.SylviaProblemReport.open());
  await f.press('Open a GitHub issue');
  await f.page.waitForFunction(() =>
    document.getElementById('problem-report-status').textContent === 'The report was copied. Paste it into the issue.');
  assert.equal((await f.opened())[0][0], ISSUES);
  assert.equal((await f.page.evaluate(() => navigator.clipboard.readText())).replace(/\r\n/g, '\n'), REPORT);
});

test('when Sylvia has stopped, the last report is shown and says so', async (t) => {
  const f = await open(t);
  await f.page.evaluate(() => { window.ownerStopped = true; return window.SylviaProblemReport.open(); });
  assert.equal(await f.box.textContent(), '');
  assert.ok((await f.status.textContent()).includes(ISSUES));
  assert.equal(await f.page.locator('#problem-report-copy').isDisabled(), true);
  await f.press('Close');
  await f.page.waitForFunction(() => !document.getElementById('problem-report-text').textContent);
  await f.page.evaluate(async () => {
    window.ownerStopped = false;
    window.SylviaProblemReport.remember();
    await new Promise(setTimeout);
    window.ownerStopped = true;
    await window.SylviaProblemReport.open();
  });
  assert.equal(await f.box.textContent(), REPORT);
  assert.match(await f.status.textContent(), /This is the last report it wrote/);
});

test('a detached panel window’s link opens the report in the main window', async (t) => {
  const f = await open(t);
  await f.page.evaluate(() => window.reportTest.dispatchPanelWindowRequest('report_problem',
    { text: 'shown', message: 'Owner words', shownAt: 'game-panels.js:12' }, {}));
  await f.page.waitForFunction(() => document.getElementById('problem-report-text').textContent);
  const [asked] = await f.asked();
  assert.deepEqual([asked.message, asked.shownAt], ['Owner words', 'game-panels.js:12']);
});
