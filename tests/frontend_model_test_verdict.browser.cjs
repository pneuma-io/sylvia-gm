// "Test model" when the service never let the model answer: the verdict and the checks name the real reason and say
// nothing of the model. The reports are the owner's (crates/sylvia-provider/tests/model_test_verdicts.rs).
const { test } = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant } = require('./browser_timeouts.cjs');
const { frontendFile, APP_PARTS } = require('./frontend_sources.cjs');
const EVIDENCE = process.env.SYLVIA_JOURNEY_EVIDENCE || null;
const ORIGIN = 'https://sylvia-model-test.test/';

async function openEditor(browser) {
  const page = await browser.newPage({ viewport: { width: 1400, height: 1500 } });
  loadTolerant(page);
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.route(`${ORIGIN}**`, async route => {
    const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    if (!['app.html', 'app.css', ...APP_PARTS, 'tutorials.js', 'tutorials.css', 'panel-workspace.js', 'shot-playback.js',
      'panel-host.js'].includes(name)) return route.abort();
    const body = frontendFile(name, { init: false, expose: { verdictTest: ['state', 'wireControls', 'openConnectionSettings'] } });
    await route.fulfill({ body, contentType: name.endsWith('.js') ? 'text/javascript' : name.endsWith('.css') ? 'text/css' : 'text/html' });
  });
  await page.goto(ORIGIN);
  await page.evaluate(async () => {
    const api = window.verdictTest;
    const settings = {
      default_model: null,
      presets: [{ provider_id: 'custom', name: 'Custom service', mode: 'custom', base_url: '', endpoint_editable: true }],
      configured: [{ provider_id: 'my-service', preset_id: 'custom', name: 'My service', mode: 'custom',
        base_url: 'https://service.example.test/v1', credential_configured: true,
        models: [{ id: 'a-model', name: 'A model', canonical_id: 'my-service/a-model', transport: 'chat_completions',
          configured_context_window: 64000, effective_context_window: 64000, max_output_tokens: 8192 }] }],
    };
    api.state.bridge = {
      provider_settings: async () => structuredClone(settings),
      model_choices: async () => [],
      validate_provider_model: async () => window.report,
    };
    document.getElementById('connecting-overlay').style.display = 'none';
    document.getElementById('session-frame').style.display = 'flex';
    api.wireControls();
    await api.openConnectionSettings('my-service');
    document.getElementById('provider-continue-btn').click();
  });
  return { page, errors };
}

const report = (checks, untested) => ({ reachability: 'passed', authentication: 'passed', model_discovery: 'passed',
  transport: 'unverified', streaming: 'unverified', tool_calling: 'unverified', agent_ready: false, ...checks,
  ...(untested && { untested }) });
const NOT_CHECKED = ['Reply format not checked', 'Streaming not checked', 'Agent tools not checked'];

test('a refused test says what the service said, and nothing of the model', async () => {
  const browser = await chromium.launch({ channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined), headless: true });
  try {
    const { page, errors } = await openEditor(browser);
    const panel = page.locator('#provider-validation-report');
    const tested = async (name, answer) => {
      await page.evaluate(value => { window.report = value; }, answer);
      await page.locator('#validate-provider-btn').click();
      await page.waitForFunction(title => document.querySelector('#provider-validation-report h4')?.textContent === title,
        answer.untested?.title || 'Limited compatibility');
      if (EVIDENCE) await page.screenshot({ path: path.join(EVIDENCE, `model-test-${name}.png`) });
      return { checks: await panel.locator('.provider-validation-check').allInnerTexts(),
        says: await panel.locator('p').innerText(), whole: await panel.innerText() };
    };
    for (const [name, checks, untested, listed] of [
      ['limit', {}, { title: 'Usage limit reached',
        says: 'The service says its usage limit is reached. This model wasn’t tested. Try again later, or check your allowance with the service.' },
      ['Server connected', 'API key accepted', 'Models found', ...NOT_CHECKED]],
      ['error', {}, { title: 'The service had an error',
        says: 'The service answered with an error of its own. This model wasn’t tested. Try again later. If you run the server yourself, check it.' },
      ['Server connected', 'API key accepted', 'Models found', ...NOT_CHECKED]],
      ['key', { authentication: 'failed', model_discovery: 'unverified' }, { title: 'Key refused',
        says: 'The service refused this connection’s key. This model wasn’t tested. Enter a new key, then test again.' },
      ['Server connected', 'API key rejected', 'Models not checked', ...NOT_CHECKED]],
    ]) {
      const shown = await tested(name, report(checks, untested));
      assert.deepEqual(shown.checks.map(text => text.replace(/^[^A-Za-z]+/, '')), listed, name);
      assert.equal(shown.says, untested.says, name);
      assert.doesNotMatch(shown.whole, /can chat|could not use|Could not connect|Limited/, name);
      assert.equal(await page.locator('#provider-settings-status').innerText(), 'The model wasn’t tested. The reason is above.');
    }
    // A model that did answer, without the tools, is still judged.
    const judged = await tested('judged', report({ transport: 'passed', streaming: 'passed', tool_calling: 'failed' }));
    assert.match(judged.says, /could not use agent tools/);
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});
