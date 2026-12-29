// The panel buttons after a reply, on an SRD Lite campaign: real rendered UI, the Rust host and owner, and
// a stand-in model that takes three seconds over every answer. Between replies Sylvia works on the chat by
// itself, and once the chat is long enough it has the model shorten it, which takes seconds. The browser
// session crates/sylvia-compare/browser/srd-lite-buttons-after-reply.session.json starts the campaign
// (Rift Awakening) on a small window and names it here.
//
// First the player only writes messages. After every reply the buttons that were on before it must be on
// again with nothing clicked, and stay on, until one of the replies was followed by a shortening. Then the
// player presses a button as soon as each reply has ended. Every press goes through, and the chat is still
// shortened, by the replies themselves. Last, every reply ends with a question from the rules, and the player
// answers it at once: the Game Master goes on from every answer with nothing typed.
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
const COMPANION = JSON.parse(
  fs.readFileSync(path.join(__dirname, '../app-data/campaign/ready-campaigns.json'), 'utf8'),
).campaigns.find((/** @type {{id: string}} */ campaign) => campaign.id === 'rift-awakening').party[1].character
  .participant.name;
const STORY = 'The road bent north along the river, and I told the others what the ferryman had said. ';

/** @param {string} tool @param {object} args */
const call = (tool, args) => `[call:${tool} ${JSON.stringify(args)}]`;
/** The player's bard gives the companion a die to add to a roll. @param {string} player @param {string} companion */
const givesADie = (player, companion) =>
  call('use_srd_bardic_inspiration', {
    actor: player,
    actor_state: player,
    ally_state: companion,
    ally_distance: 10,
    ally_can_see_or_hear_bard: true,
  });
/** The companion fails a check nobody can pass, and the rules ask whether to add the die. @param {string} companion */
const failsACheck = (companion) =>
  call('d20_test', {
    actor: companion,
    actor_state: companion,
    kind: 'ability_check',
    skill: 'athletics',
    ability: 'strength',
    target_number: 40,
    circumstantial_modifier: 0,
    advantage: false,
    disadvantage: false,
  });
/** The player's character and the first companion. @param {import('playwright').Page} page */
async function partyIds(page) {
  const panels = await command(page, 'campaign_panels', { campaign_id: campaignId });
  const player = panels.player_control?.focused_actor_id || panels.player_control?.actors?.[0]?.id;
  const members = panels.surfaces.flatMap((/** @type {any} */ surface) => surface.data?.participants || []);
  const companion = members.find((/** @type {any} */ member) => member.data?.name === COMPANION)?.id;
  assert.ok(player && companion, `the party's ids: ${player}, ${companion}`);
  return { player, companion };
}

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

/** The page's next request for one of `methods` and its answer, which must be a good one.
 * @param {import('playwright').Page} page @param {string[]} methods @param {string} [words] */
async function answerTo(page, methods, words = '') {
  const response = await page.waitForResponse(
    (response) => {
      if (new URL(response.url()).pathname !== '/api/command') return false;
      const asked = response.request().postDataJSON();
      return methods.includes(asked?.method) && JSON.stringify(asked.params).includes(words);
    },
    { timeout: 120000 },
  );
  const answer = await response.json();
  const { method, params } = response.request().postDataJSON();
  assert.ok(answer.ok, `${method}: ${JSON.stringify(answer).slice(0, 600)}`);
  return { method, params, result: answer.result };
}

/** Press the first button in sight that is on, and see its action done and told. Answers what it pressed.
 * @param {import('playwright').Page} page */
async function press(page) {
  const button = page.locator('#ruleset-panels [data-panel-action-id]:enabled:visible').first();
  const name = await button.innerText();
  const taken = answerTo(page, ['compose_action_sequence', 'execute_panel_action', 'execute_player_action']);
  const ran = answerTo(page, ['execute_action_sequence']);
  const told = answerTo(page, ['submit_session_input']);
  // Awaited below only for a queued action.
  for (const later of [ran, told]) later.catch(() => {});
  await button.click();
  const { method, result } = await taken;
  if (method !== 'compose_action_sequence') return name;
  // The page runs an action the rules mark automatic by itself. Any other waits for Execute, in a queue that
  // can be a tab behind another panel.
  if (result.steps.at(-1).response_policy !== 'automatic') {
    const execute = page.locator('[data-sequence-execute]:visible').first();
    const tab = page.locator('.ruleset-panel-tab[data-workspace-panel="sylvia.action-queue"]:visible').first();
    await execute.or(tab).first().waitFor();
    if (!(await execute.isVisible())) await tab.click();
    await page.locator('[data-sequence-execute]:enabled:visible').first().click();
  }
  const steps = (await ran).result.steps;
  assert.equal(steps.at(-1).status, 'committed', `${name}: ${JSON.stringify(steps).slice(0, 600)}`);
  await told;
  return name;
}

/** How often the chat has been shortened. @param {import('playwright').Page} page @param {string} sessionId */
async function shortenings(page, sessionId) {
  const history = await command(page, 'session_history_page', {
    session_id: sessionId,
    before_sequence: null,
    limit: 80,
  });
  return history.messages.filter((message) => message.content?.kind === 'working_context_checkpoint').length;
}

test('the panel buttons are on and work as soon as a reply has ended, also while the chat is shortened', async () => {
  const browser = await chromium.launch({
    headless: true,
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
  });
  /** @type {import('playwright').Page | null} */
  let shown = null;
  try {
    const context = await browser.newContext({ viewport: { width: 1920, height: 1080 } });
    const page = await context.newPage();
    page.setDefaultTimeout(60000);
    shown = page;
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

    console.log(`the buttons that are on: ${before.join('; ')}`);
    let sessionId = '';
    let done = 0;
    /** @type {number[]} */
    const waited = [];
    for (let reply = 1; reply <= REPLIES && !done; reply += 1) {
      await page.waitForFunction(() => !document.getElementById('player-input').disabled);
      await page.locator('#player-input').fill(`Day ${reply}. ${STORY.repeat(140)}`);
      const answered = answerTo(page, ['submit_session_input'], `Day ${reply}. `);
      await page.locator('#send-btn').click();
      sessionId = (await answered).params.sessionId;
      assert.ok(sessionId, 'the message names its chat');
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
      let off = 0;
      for (let look = 0; look < 24 && !done; look += 1) {
        const on = new Set(await buttonsOn(page));
        // One look can fall while the panels are drawn again.
        off = before.every((button) => on.has(button)) ? 0 : off + 1;
        assert.ok(off < 2, `after reply ${reply} a button went off again while Sylvia worked on the chat`);
        done = await shortenings(page, sessionId);
        if (!done) await page.waitForTimeout(500);
      }
    }
    console.log(`the buttons were back after ${waited.join(', ')} ms`);
    assert.ok(done, `the chat was not shortened within ${REPLIES} replies`);

    /** @type {string[]} */
    const pressed = [];
    for (let reply = REPLIES + 1; reply <= 2 * REPLIES && (await shortenings(page, sessionId)) === done; reply += 1) {
      await page.waitForFunction(() => !document.getElementById('player-input').disabled);
      await page.locator('#player-input').fill(`Day ${reply}. ${STORY.repeat(140)}`);
      const answered = answerTo(page, ['submit_session_input'], `Day ${reply}. `);
      await page.locator('#send-btn').click();
      await answered;
      pressed.push(await press(page));
    }
    console.log(`pressed as each reply ended: ${pressed.join('; ')}`);
    assert.ok(pressed.length > 0, 'a button was pressed');
    assert.ok((await shortenings(page, sessionId)) > done, 'the presses did not keep the chat from being shortened');

    // Every reply now ends at a question. The die is kept each time, so the next check asks again.
    const { player, companion } = await partyIds(page);
    const shortened = await shortenings(page, sessionId);
    let answers = 0;
    for (let reply = 1; reply <= REPLIES && (await shortenings(page, sessionId)) === shortened; reply += 1) {
      await page.waitForFunction(() => !document.getElementById('player-input').disabled);
      const asks = `${reply === 1 ? givesADie(player, companion) : ''} ${failsACheck(companion)}`;
      await page.locator('#player-input').fill(`Night ${reply}. ${STORY.repeat(140)} ${asks}`);
      const ended = answerTo(page, ['submit_session_input'], `Night ${reply}. `);
      await page.locator('#send-btn').click();
      await ended;
      const card = page.locator('.mechanics-choice-card');
      const saved = answerTo(page, ['resolve_mechanics_choice']);
      const told = answerTo(page, ['submit_session_input'], '"automaticResponse":true');
      for (const later of [saved, told]) later.catch(() => {});
      await card.getByRole('button', { name: 'Keep it for later', exact: true }).click();
      await saved;
      const asked = (await told).params;
      assert.equal(JSON.stringify(asked).includes('Night'), false, 'nothing was typed');
      answers += 1;
      await page.locator('#stop-btn').waitFor({ state: 'hidden', timeout: 120000 });
    }
    console.log(`questions answered as their reply ended, each gone on from: ${answers}`);
    assert.ok((await shortenings(page, sessionId)) > shortened, 'the chat was past its line while questions were answered');
    assert.deepEqual(errors, []);
  } catch (error) {
    if (shown && shots) {
      fs.mkdirSync(shots, { recursive: true });
      await shown.screenshot({ path: path.join(shots, 'stopped-here.png') });
      const queue = shown.locator('.action-sequence');
      console.log(`the queue when it stopped: ${(await queue.allInnerTexts()).join(' | ')}`);
    }
    throw error;
  } finally {
    await browser.close();
  }
});
