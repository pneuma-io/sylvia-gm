// Starting Sylvia in the shipped page, with a saved campaign and a host that answers slowly.
// Browser composition proof only: not native window, provider or installed acceptance.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant, TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile } = require('./frontend_sources.cjs');
const frontend = path.resolve(__dirname, '../src-tauri/frontend');

const CAMPAIGN = { campaign_id: 'lantern', display_name: 'The Lantern Road', lifecycle: 'active', availability: 'ready',
  ruleset_id: 'example', ruleset_label: 'Example Rules', campaign_setting_id: 'example', campaign_setting_label: 'Example',
  revision: 4, session_activity_ordinal: 9, sessions: [{ session_id: 'lantern-gm', role: 'dm', status: 'active',
    provider_id: 'synthetic', model_id: 'synthetic-model' }] };

for (const [name, viewport] of [['desktop', { width: 1920, height: 1080 }], ['phone', { width: 390, height: 844 }]])
  test(`while a saved campaign loads, the page never says there is none (${name})`, { timeout: TEST_TIMEOUT_MS }, async () => {
    const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'] });
    try {
      const page = await browser.newPage({ viewport });
      loadTolerant(page);
      const errors = [];
      page.on('pageerror', (error) => errors.push(error.message));
      await page.route('https://sylvia-start.test/**', async (route) => {
        const file = new URL(route.request().url()).pathname.slice(1) || 'app.html';
        const full = path.join(frontend, file);
        if (!full.startsWith(frontend) || !fs.existsSync(full)) return route.abort();
        await route.fulfill({ body: frontendFile(file, {}), contentType: file.endsWith('.js') ? 'text/javascript'
          : file.endsWith('.css') ? 'text/css' : file.endsWith('.png') ? 'image/png' : 'text/html' });
      });
      await page.addInitScript((campaign) => {
        localStorage.setItem('sylvia-gm-home-tutorial-v1', JSON.stringify({ status: 'completed', step: 0 }));
        // Each read waits for the test, which looks at the page before it answers.
        window.waiting = [];
        const answers = {
          application_info: { version: '0.0.0', platform: 'windows' },
          provider_settings: { configured: [] },
          model_choices: [],
          campaign_index: [campaign],
          builder_chat_index: [],
        };
        const bridge = {};
        for (const [command, answer] of Object.entries(answers))
          bridge[command] = () => new Promise((resolve) => window.waiting.push({ command, go: () => resolve(answer) }));
        window.__sylviaGMBridge = bridge;
      }, CAMPAIGN);
      await page.goto('https://sylvia-start.test/app.html');

      const seen = [];
      for (;;) {
        await page.waitForFunction(() => window.waiting.length || !document.getElementById('home-view').hidden);
        const step = await page.evaluate(() => {
          const overlay = document.getElementById('connecting-overlay');
          const at = document.elementFromPoint(innerWidth / 2, innerHeight / 2);
          return { command: window.waiting[0]?.command || null, covered: overlay.contains(at),
            starting: overlay.classList.contains('connecting-starting'),
            reachable: !document.getElementById('session-frame').inert };
        });
        if (!step.command) break;
        assert.deepEqual(step, { command: step.command, covered: true, starting: true, reachable: false },
          `waiting for ${step.command}`);
        seen.push(step.command);
        if (process.env.SYLVIA_START_SHOTS && step.command === 'campaign_index')
          await page.screenshot({ path: path.join(process.env.SYLVIA_START_SHOTS, `start-${name}.png`) });
        await page.evaluate(() => window.waiting.shift().go());
        if (seen.length > 20) assert.fail('the page keeps asking');
      }
      assert.ok(seen.includes('campaign_index') && seen.includes('model_choices'), seen.join());
      // Home, uncovered, with the campaign to continue.
      await page.locator('#home-recent').getByText('The Lantern Road').first().waitFor();
      assert.equal(await page.locator('#connecting-overlay').isVisible(), false);
      assert.equal(await page.getByText('No campaign open').isVisible(), false);
      assert.equal(await page.locator('#session-frame').evaluate((frame) => frame.inert), false);
      assert.deepEqual(errors, []);
      if (process.env.SYLVIA_START_SHOTS)
        await page.screenshot({ path: path.join(process.env.SYLVIA_START_SHOTS, `home-${name}.png`) });
    } finally {
      await browser.close();
    }
  });
