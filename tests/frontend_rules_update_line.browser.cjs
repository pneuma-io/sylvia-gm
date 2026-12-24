// The one line on a campaign that leads to the rules update card: shown while this copy of the app
// has a later version of the campaign's Ruleset, put away for good by the player, gone once the
// campaign has the version. The real page over a synthetic bridge.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant, TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile } = require('./frontend_sources.cjs');
const frontend = path.resolve(__dirname, '../src-tauri/frontend');
const fixture = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures/srd-lite-combat-projection.json'), 'utf8'));
const TYPES = { '.js': 'text/javascript', '.css': 'text/css', '.png': 'image/png', '.html': 'text/html' };

/** Load the page on a campaign whose newer rules are `newer`. */
async function open(page, newer) {
  await page.goto('https://sylvia-line.test/app.html');
  await page.evaluate(
    ({ projection, newer }) => {
      const { state, ...api } = window.lineTest;
      document.getElementById('connecting-overlay').classList.add('hidden');
      document.getElementById('session-frame').style.display = 'flex';
      window.lineNewer = newer;
      const campaign = projection.campaign_id;
      Object.assign(state, {
        view: 'session',
        activeCampaignId: campaign,
        activeSessionId: 'gm',
        activeSessionRole: 'dm',
        activeSnapshot: { campaign_id: campaign, revision: projection.revision },
        campaigns: [
          {
            campaign_id: campaign,
            display_name: 'Synthetic campaign',
            lifecycle: 'active',
            sessions: [{ session_id: 'gm', role: 'dm', status: 'active' }],
          },
        ],
        bridge: {
          campaign_panels: async () => projection,
          action_sequence: async () => null,
          player_options: async () => ({
            campaign_id: campaign,
            revision: projection.revision,
            closed: null,
            newer_rules: window.lineNewer,
            characters: [],
            shared: [],
          }),
          campaign_rules_update_options: () =>
            new Promise((resolve) => {
              window.lineRead = resolve;
            }).then(() => ({
              current_label: 'Example Rules 1.0.0',
              candidates: ['1.9.0', '2.0.0'].map((version) => ({
                candidate_id: version,
                label: `Example Rules ${version}`,
                closure_sha256: 'a'.repeat(64),
              })),
            })),
          preview_campaign_rules_update: async (id, candidate) => {
            if (window.linePreview === 'working')
              throw new Error('campaign_work_in_progress: Campaign has active work');
            const conflicts =
              window.linePreview === 'playing' ? [{ path: 'session', message: 'Reach a checkpoint.' }] : [];
            return {
              campaign_id: id,
              campaign_name: 'Synthetic campaign',
              candidate_id: candidate,
              conflicts,
              compatible: !conflicts.length,
              current_label: 'Example Rules 1.0.0',
              selected_label: `Example Rules ${candidate}`,
              changes: [
                {
                  package_id: 'example.rules',
                  from_version: '1.0.0',
                  to_version: candidate,
                  changed_files: ['runtime.yaml'],
                },
              ],
              recovery: 'Export the campaign first to keep a copy with the earlier rules.',
            };
          },
        },
      });
      document.getElementById('chronology').innerHTML =
        '<div class="story-card talk"><p>Synthetic narration.</p></div>';
      api.wireControls();
      api.showSessionView();
    },
    { projection: fixture, newer },
  );
  await refresh(page);
}

const refresh = (page) =>
  page.evaluate(async () => {
    await window.lineTest.renderRulesetPanels(window.lineTest.state.activeCampaignId, true);
  });

test('newer rules are said once, in one line that opens the update card', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({
    headless: true,
    args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
  });
  try {
    const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
    loadTolerant(page);
    const errors = [];
    page.on('pageerror', (error) => errors.push(error.message));
    await page.route('https://sylvia-line.test/**', async (route) => {
      const name = new URL(route.request().url()).pathname.slice(1);
      const file = path.join(frontend, name);
      if (!file.startsWith(frontend) || !fs.existsSync(file)) return route.abort();
      await route.fulfill({
        contentType: TYPES[path.extname(name)] || 'application/octet-stream',
        body: frontendFile(name, {
          init: false,
          expose: { lineTest: ['state', 'wireControls', 'showSessionView', 'renderRulesetPanels'] },
        }),
      });
    });
    const line = page.locator('#rules-update-line');

    // Nothing newer: no line.
    await open(page, null);
    assert.equal(await line.isVisible(), false);

    // Something newer: one line above the play area, which stays usable.
    await open(page, '2.0.0');
    assert.equal(await line.locator('span').innerText(), 'Newer rules are available for this campaign.');
    const [box, play, composer] = await Promise.all(
      ['#rules-update-line', '#play-columns', '.input-composer'].map((selector) =>
        page.locator(selector).boundingBox(),
      ),
    );
    if (process.env.SYLVIA_TEST_SCREENSHOTS)
      await page.screenshot({ path: path.join(process.env.SYLVIA_TEST_SCREENSHOTS, 'update-line.png') });
    assert.ok(box.height < 40, `one line, ${box.height} px`);
    assert.ok(box.y + box.height <= play.y + 1, 'it covers nothing of the game');
    assert.ok(composer.y + composer.height <= 900, 'the composer stays on the page');

    // It opens the card on the newest version, whichever version is listed first.
    const card = (name) => page.locator(`#campaign-rules-update [data-rules="${name}"]`);
    const inView = (/** @type {string} */ name) =>
      card(name).evaluate((item) => {
        const { top, bottom } = item.getBoundingClientRect();
        const box = document.querySelector('.settings-content').getBoundingClientRect();
        return top >= box.top && bottom <= box.bottom;
      });
    const see = async (/** @type {string} */ moment, /** @type {RegExp} */ status) => {
      await page.evaluate((value) => {
        window.linePreview = value;
      }, moment);
      await line.getByRole('button', { name: 'See the update' }).click();
      // It says it is reading from the click until the answer.
      assert.equal(await card('status').innerText(), 'Checking the update…');
      assert.ok(await inView('status'), 'the waiting line is in view');
      await page.evaluate(() => window.lineRead());
      await card('status').filter({ hasText: status }).waitFor();
      assert.equal(await card('versions').inputValue(), '2.0.0');
      for (const name of ['load', 'status']) assert.ok(await inView(name), `${name} is in view`);
      if (process.env.SYLVIA_TEST_SCREENSHOTS)
        await page.screenshot({ path: path.join(process.env.SYLVIA_TEST_SCREENSHOTS, `update-card-${moment}.png`) });
    };
    await see('stopped', /press Apply update\.$/);
    assert.match(await card('review').innerText(), /Example Rules 1\.0\.0 → Example Rules 2\.0\.0/);
    assert.equal(await card('adopt').isVisible(), true);
    await page.locator('#close-settings-btn').click();
    // In play: the changes, and one sentence on what to do first.
    await see('playing', /^To update, press Stop Session first, then Review update\.$/);
    assert.match(await card('review').innerText(), /→ Example Rules 2\.0\.0/);
    assert.doesNotMatch(await card('review').innerText(), /blocked|checkpoint/);
    assert.equal(await card('adopt').isVisible(), false);
    await page.locator('#close-settings-btn').click();
    // While a reply runs nothing can be read: the sentence alone.
    await see('working', /^Sylvia is responding\. When the reply ends, press Review update\.$/);
    assert.equal(await card('review').isVisible(), false);
    await page.locator('#close-settings-btn').click();
    assert.equal(await line.isVisible(), true, 'looking is not putting it away');

    // Adopted: the campaign has the newest version, so nothing is newer.
    await page.evaluate(() => {
      window.lineNewer = null;
    });
    await refresh(page);
    assert.equal(await line.isVisible(), false);

    // Put away: it stays away for that version, through a restart, and comes back for a later one.
    await open(page, '2.0.0');
    await line.getByRole('button', { name: 'Dismiss' }).click();
    assert.equal(await line.isVisible(), false);
    await refresh(page);
    assert.equal(await line.isVisible(), false);
    await open(page, '2.0.0');
    assert.equal(await line.isVisible(), false);
    await open(page, '2.1.0');
    assert.equal(await line.isVisible(), true);
    // A host that can't update a campaign, such as the Combat Lab, never shows it.
    await page.evaluate(() => {
      delete window.lineTest.state.bridge.campaign_rules_update_options;
    });
    await refresh(page);
    assert.equal(await line.isVisible(), false);
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});
