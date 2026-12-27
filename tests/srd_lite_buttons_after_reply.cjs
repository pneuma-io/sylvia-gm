// The panel buttons after a reply, on an SRD Lite campaign: real rendered UI, the Rust host and owner, and
// a stand-in model that takes three seconds over every answer. Between replies Sylvia works on the chat by
// itself, and once the chat is long enough it has the model shorten it, which holds the campaign for
// seconds. The browser session crates/sylvia-compare/browser/srd-lite-buttons-after-reply.session.json
// starts the campaign (Rift Awakening) on a small window and names it here.
//
// The player only writes messages. After every reply the buttons that were on before it must be on again
// with nothing clicked, until one of the replies was followed by a shortening.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');

const origin = process.env.SYLVIA_TEST_WEBUI_ORIGIN;
const campaignId = process.env.SYLVIA_TEST_CAMPAIGN_ID;
const shots = process.env.SYLVIA_WEBUI_QA_OUTPUT;
/** More than the window needs: about six messages of this length pass the line. */
const REPLIES = 14;
const STORY = 'The road bent north along the river, and I told the others what the ferryman had said. ';

/** @param {import('playwright').Page} page @param {string} method @param {object} params */
async function command(page, method, params) {
  const answer = await page.evaluate(
    async ({ method, params }) => {
      const response = await fetch('/api/command', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', 'X-Sylvia-WebUI': '1' },
        body: JSON.stringify({ id: `journey-${Date.now()}`, method, params }),
      });
      return response.json();
    },
    { method, params },
  );
  assert.ok(answer.ok, JSON.stringify(answer).slice(0, 600));
  return answer.result;
}

/** The panel buttons that are on, by panel, action and creature. @param {import('playwright').Page} page */
async function buttonsOn(page) {
  return page.evaluate(() =>
    [...document.querySelectorAll('#ruleset-panels [data-panel-action-id]')]
      .filter((button) => !(/** @type {HTMLButtonElement} */ (button).disabled))
      .map((button) => {
        const { panelActionId, panelActorId } = /** @type {HTMLElement} */ (button).dataset;
        const panel = /** @type {HTMLElement | null} */ (button.closest('[data-panel-id]'));
        return [panel?.dataset.panelId, panelActionId, panelActorId].join(' ');
      }),
  );
}

/** Whether the chat has been shortened. @param {import('playwright').Page} page @param {string} sessionId */
async function shortened(page, sessionId) {
  const history = await command(page, 'session_history_page', {
    session_id: sessionId,
    before_sequence: null,
    limit: 80,
  });
  return history.messages.some((message) => message.content?.kind === 'working_context_checkpoint');
}

test('the panel buttons come back by themselves after every reply, also while the chat is shortened', async () => {
  const browser = await chromium.launch({
    headless: true,
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
  });
  try {
    const context = await browser.newContext({ viewport: { width: 1920, height: 1080 } });
    const page = await context.newPage();
    page.setDefaultTimeout(60000);
    const errors = [];
    page.on('pageerror', (error) => errors.push(error.message));
    await page.goto(origin + '/app.html');
    await page.locator('#home-view').waitFor({ state: 'visible' });
    await page.locator('#connecting-overlay').waitFor({ state: 'hidden' });
    await page.locator('#home-tutorial').waitFor({ state: 'hidden' });
    await page.locator(`#home-recent [data-home-campaign-id="${campaignId}"]`).click();
    await page.locator('#home-view').waitFor({ state: 'hidden' });
    await page.locator('#player-input').waitFor({ state: 'visible' });
    await page.locator('[data-view-mode="balanced"]').click();
    await page.waitForFunction(
      () => document.querySelectorAll('#ruleset-panels [data-panel-action-id]:enabled').length > 0,
    );
    // Let the checks of the buttons answer before counting them.
    await page.waitForTimeout(3000);
    const before = await buttonsOn(page);
    assert.ok(before.length > 0, 'the panels have buttons that are on');

    let sessionId = '';
    let done = false;
    /** @type {number[]} */
    const waited = [];
    for (let reply = 1; reply <= REPLIES && !done; reply += 1) {
      await page.waitForFunction(() => !document.getElementById('player-input').disabled);
      await page.locator('#player-input').fill(`Day ${reply}. ${STORY.repeat(140)}`);
      const answered = page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === '/api/command' &&
          response.request().postDataJSON()?.method === 'submit_session_input',
        { timeout: 120000 },
      );
      await page.locator('#send-btn').click();
      const response = await answered;
      sessionId = response.request().postDataJSON().params.sessionId;
      assert.ok(sessionId, 'the message names its chat');
      const answer = await response.json();
      assert.ok(answer.ok, JSON.stringify(answer).slice(0, 600));
      const ended = Date.now();
      let missing = before;
      while (missing.length && Date.now() - ended < 120000) {
        const on = new Set(await buttonsOn(page));
        missing = before.filter((button) => !on.has(button));
        if (missing.length) await page.waitForTimeout(250);
      }
      waited.push(Date.now() - ended);
      if (missing.length && shots) {
        fs.mkdirSync(shots, { recursive: true });
        await page.screenshot({ path: path.join(shots, 'buttons-off.png') });
      }
      assert.deepEqual(missing, [], `after reply ${reply}, off for ${waited.at(-1)} ms`);
      // The next message would stop a shortening under way, so it gets time to finish.
      for (let look = 0; look < 24 && !done; look += 1) {
        done = await shortened(page, sessionId);
        if (!done) await page.waitForTimeout(500);
      }
    }
    console.log(`the buttons were back after ${waited.join(', ')} ms`);
    assert.ok(done, `the chat was not shortened within ${REPLIES} replies`);
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});
