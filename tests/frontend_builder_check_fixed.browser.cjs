// The Builder chat drops a refused character check once a later check of the draft passes, and
// keeps a refusal nothing has answered yet. Shipped frontend, synthetic saved history.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant } = require('./browser_timeouts.cjs');
const { frontendFile, APP_PARTS } = require('./frontend_sources.cjs');
const frontend = path.resolve(__dirname, '../src-tauri/frontend');

const REFUSAL = "This spell lineage must match the character's species.";

/** The Builder chat for these saved messages, as its text. */
async function builderChat(browser, messages) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 850 } });
  loadTolerant(page);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('https://sylvia-check.test/**', async (route) => {
    const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    const file = path.resolve(frontend, name);
    if (!file.startsWith(frontend + path.sep) || !fs.existsSync(file)) return route.abort();
    let body = fs.readFileSync(file);
    if (APP_PARTS.includes(name))
      body = frontendFile(name, {
        init: false,
        expose: { checkQA: ['state', 'renderBuilderHistory', 'ensureSessionActivity'] },
      });
    await route.fulfill({
      body,
      contentType: name.endsWith('.js')
        ? 'text/javascript'
        : name.endsWith('.css')
          ? 'text/css'
          : name.endsWith('.png')
            ? 'image/png'
            : 'text/html',
    });
  });
  await page.goto('https://sylvia-check.test/');
  await page.evaluate((messages) => {
    const { state, renderBuilderHistory, ensureSessionActivity } = window.checkQA;
    document.getElementById('connecting-overlay').style.display = 'none';
    document.getElementById('session-frame').style.display = 'flex';
    state.view = 'session';
    state.activeSessionId = 'check-chat';
    state.activeSessionRole = 'builder';
    state.activeCampaignId = null;
    const chat = {
      display_name: 'Check fixture',
      session: { session_id: 'check-chat', role: 'builder', status: 'active', provider_id: 'test', model_id: 'test' },
    };
    state.builderChats = [chat];
    state.bridge = { session_context: async () => ({ messages }), builder_chat_index: async () => [chat] };
    const activity = ensureSessionActivity({ sessionId: 'check-chat', sessionRole: 'builder', campaignId: null });
    renderBuilderHistory(activity, { messages });
  }, messages);
  const text = await page.locator('#chronology').textContent();
  assert.deepEqual(errors, []);
  await page.close();
  return text;
}

// A saved check keeps the model's arguments as JSON text; the inline draft names its character.
const draft = (name) => JSON.stringify({ summary: name, participant: { name, level: 1 }, entity_state: '{}' });
const evidence = (sequence, tool_name, args, result) => ({
  message_id: `check-${sequence}`,
  sequence,
  kind: 'evidence',
  content: { kind: 'builder_tool_result', tool_name, tool_call_id: `call-${sequence}`, arguments: args, result },
});
const refused = (sequence, name = 'Ilyra') =>
  evidence(sequence, 'check_participant_draft', draft(name), {
    success: false,
    status: 'rejected',
    code: 'character_initial_state_rule_rejected',
    message: REFUSAL,
    validation_errors: [
      {
        code: 'character_initial_state_rule_rejected',
        phase: 'character_initial_state',
        message: REFUSAL,
        path: 'initial_state_validation',
        guidance: "Correct the indicated character choice or the Ruleset's validation declaration.",
      },
    ],
  });
const passed = (sequence, name = 'Ilyra') =>
  evidence(sequence, 'check_participant_draft', draft(name), { success: true, status: 'valid_draft', published: false });
const user = { message_id: 'ask', sequence: 1, kind: 'user', content: { text: 'Make me a wood elf druid.' } };

test('the Builder chat drops a refused check once a later check passes', async () => {
  const browser = await chromium.launch({
    headless: true,
    args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
  });
  try {
    const waiting = await builderChat(browser, [user, refused(2)]);
    assert(waiting.includes(REFUSAL), 'a refusal nothing has answered yet shows');
    // In the validator's words only: no field path, no guidance written for the Builder.
    assert(!/initial_state_validation|Correct the indicated/.test(waiting), 'no Builder internals');
    assert.equal(waiting.split(REFUSAL).length, 2, 'the reason shows once');

    // Another character's passing check leaves this one's refusal showing.
    const other = await builderChat(browser, [user, refused(2, 'Ilyra'), passed(3, 'Bram')]);
    assert(other.includes(REFUSAL), "a draft the Builder left still says why");

    const fixed = await builderChat(browser, [user, refused(2), passed(3)]);
    assert(!fixed.includes(REFUSAL), 'the fixed refusal is gone');
    assert(fixed.includes('Character draft checked'));
    assert(fixed.includes('Its starting numbers are worked out, and it is ready to save.'));
  } finally {
    await browser.close();
  }
});
