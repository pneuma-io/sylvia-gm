// Stop, Retry, switching away and reopening, played through the rendered controls.
//
// The shipped frontend starts normally and unmodified; a scripted owner stands in for the desktop
// host (tests/stop_resume/). Browser journeys only: not native-window, installed or real-model
// acceptance. tests/stop_resume/contract.cjs checks the scripted owner against the real one.
'use strict';

const { test } = require('node:test');
const { TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const assert = require('node:assert/strict');
const { RESETS_AT, ScriptedOwner } = require('./stop_resume/scripted-owner.cjs');
const path = require('node:path');
const { launchBrowser, hostContext, openSylvia, controls, contrast, focusLook, focusShown, placement } =
  require('./stop_resume/journey-page.cjs');

const CAMPAIGNS = ['Greyhook', 'Saltmarsh'];
const THEMES = ['slate', 'sylvia', 'sylvia-dark'];
// Optional folder for review screenshots; the checks never depend on it.
const EVIDENCE = process.env.SYLVIA_JOURNEY_EVIDENCE || null;
async function shot(page, name) {
  if (!EVIDENCE) return;
  // Jump running entrance transitions to their end so the picture shows the settled state.
  await page.evaluate(() => document.getAnimations().filter(animation => animation.playState === 'running' &&
    animation.effect?.getComputedTiming().endTime !== Infinity).forEach(animation => animation.finish()));
  await page.screenshot({ path: path.join(EVIDENCE, `${name}.png`) });
}

async function journey(run, options = {}) {
  const owner = new ScriptedOwner(CAMPAIGNS);
  const browser = await launchBrowser();
  try {
    const context = await hostContext(browser, owner, options);
    const { page, errors } = await openSylvia(context);
    await run({ owner, context, page, ui: controls(page) });
    assert.deepEqual(errors, [], 'no page errors');
    assert.deepEqual(owner.unsupported, [], 'the frontend used only commands the scripted owner implements');
  } finally { await browser.close(); }
}

// Wait until a control is enabled (a state wait, never a sleep).
const enabled = (page, locator) => locator.and(page.locator(':enabled')).waitFor();

async function openCampaign(page, ui, name) {
  await ui.campaign(name).click();
  await ui.title.filter({ hasText: name }).waitFor();
  await enabled(page, ui.composer);
}

async function send(ui, text) {
  await ui.composer.fill(text);
  await ui.composer.press('Enter');
}

test('Stop: a held reply stops, keeps the message without a reply, and the next message redirects it',
  { timeout: TEST_TIMEOUT_MS }, async () => {
    await journey(async ({ owner, page, ui }) => {
      await openCampaign(page, ui, 'Greyhook');
      await send(ui, '[hold] I listen at the door.');
      await owner.working('Greyhook');
      await ui.stop.waitFor();
      assert.equal(await ui.send.isVisible(), false, 'Send gives way to Stop while the GM works');
      await ui.stop.click();
      await ui.status.filter({ hasText: 'Stopped' }).waitFor();
      await ui.send.waitFor();
      assert.equal(await ui.stop.isVisible(), false);
      await ui.story.getByText('[hold] I listen at the door.').waitFor();
      assert.equal(await ui.story.getByText('The Game Master answers').count(), 0, 'the stopped message has no reply');
      assert.equal(await ui.composer.isEnabled(), true, 'a stopped reply can be redirected by a new message');
      await shot(page, 'stop-stopped');
      await send(ui, 'I knock instead.');
      await ui.story.getByText('The Game Master answers: I knock instead.').waitFor();
      assert.equal(await ui.retry.count(), 0, 'the redirected message replaced the Retry offer');
    });
  });

// Wait until the page has received every owner reply already sent and painted a frame. Host
// replies and this evaluation share one ordered channel, so this is a state wait, not a sleep.
const delivered = page => page.evaluate(() => new Promise(resolve =>
  requestAnimationFrame(() => requestAnimationFrame(resolve))));

const count = (owner, command) => owner.calls.filter(call => call.command === command).length;

test('manual Retry: a failed reply offers Retry, keeps the message box open, and answers once without resending',
  { timeout: TEST_TIMEOUT_MS }, async () => {
    await journey(async ({ owner, page, ui }) => {
      await openCampaign(page, ui, 'Greyhook');
      await send(ui, '[fail] I open the door.');
      await ui.retry.waitFor();
      await ui.story.getByText("No game changes were saved for this turn. Sylvia couldn't finish the response.").waitFor();
      await ui.status.filter({ hasText: 'could not connect to the provider' }).waitFor();
      assert.doesNotMatch(await ui.status.innerText(), /provider_error/, 'no owner code in player text (#223)');
      assert.equal(await ui.composer.isEnabled(), true, 'the message box stays open after a failure');
      assert.equal(await ui.send.isEnabled(), true);
      await shot(page, 'retry-offered');
      await ui.retry.click();
      await ui.story.getByText('The Game Master answers: I open the door.').waitFor();
      await ui.retry.waitFor({ state: 'detached' });
      await enabled(page, ui.composer);
      assert.equal(await ui.story.getByText('[fail] I open the door.').count(), 1, 'the message is shown once');
      assert.equal(await ui.story.getByText('The Game Master answers: I open the door.').count(), 1);
      assert.equal(count(owner, 'submit_session_input'), 1, 'Retry did not resend the message');
      assert.equal(count(owner, 'manual_retry_session'), 1);
      await shot(page, 'retry-answered');
    });
  });

// Send a message that meets the same failure on every try, press Retry twice, and check each time that the
// line under the message box says `says` and the story's box says `boxSays`.
async function failsOnEveryTry({ owner, page, ui }, { marker, says, boxSays, picture }) {
  await openCampaign(page, ui, 'Greyhook');
  await send(ui, `${marker} I open the door.`);
  const box = page.locator('.retry-card');
  for (let retries = 0; retries <= 2; retries++) {
    if (retries) await ui.retry.click();
    await owner.failedTries(retries + 1);
    await ui.status.filter({ hasText: says }).waitFor();
    assert.match(await ui.status.innerText(), retries ? /^Retry failed: / : /^Session request failed: Your message/);
    await enabled(page, ui.retry);
    await box.filter({ hasText: boxSays }).waitFor();
    await shot(page, `${picture}-${retries}`);
  }
  assert.equal(count(owner, 'manual_retry_session'), 2);
  assert.equal(count(owner, 'submit_session_input'), 1);
}

const connection = (provider_id, name, mode) => ({ provider_id, preset_id: provider_id, name, mode,
  signed_out_mark: `You’re not signed in to ${name}.`, base_url: 'https://example.invalid', credential_configured: true, header_count: 0, credential_error: null,
  models: [{ id: 'model0', canonical_id: `${provider_id}/model0`, name: `${name} model`, transport: 'claude_code',
    configured_context_window: 1000000, effective_context_window: 1000000, effective_context_source: 'configured' }] });

test('a rejected sign-in says why and what to do on every try, and Settings marks the account until it is signed in',
  { timeout: TEST_TIMEOUT_MS }, async () => {
    await journey(async (played) => {
      const { owner } = played;
      owner.connections = [connection('claude_runtime', 'Claude', 'subscription'), connection('second', 'Second', 'api')];
      await failsOnEveryTry(played, { marker: '[signin]', picture: 'sign-in-rejected',
        says: 'Claude refused this sign-in. Sign in again in Settings, then retry. Saved work is kept.',
        boxSays: 'Claude refused this sign-in. Sign in again in Settings, then retry. Saved work is kept.' });
      const { page } = played;
      // The box's button goes straight to the account that needs it.
      await page.getByRole('button', { name: 'Open Settings', exact: true }).click();
      await page.getByText('Claude refused this sign-in. Sign in again.').waitFor();
      await page.getByRole('button', { name: 'Back to your models' }).click();
      const saved = name => page.locator('.saved-model-connection').filter({ hasText: `${name} model` });
      await saved('Claude').getByText('Claude refused this sign-in.').waitFor();
      assert.match(await saved('Claude').innerText(), /Can’t be used yet · 1,000,000/);
      assert.match(await saved('Second').innerText(), /Saved · 1,000,000/);
      assert.equal(await saved('Second').locator('.settings-note-warn').count(), 0);
      await shot(page, 'sign-in-marked-in-settings');
      await saved('Claude').getByRole('button', { name: 'Sign in again', exact: true }).click();
      await page.getByText('Claude refused this sign-in. Sign in again.').waitFor();
      await shot(page, 'sign-in-marked-account');
      await page.getByRole('button', { name: 'Sign in again with Claude Code' }).click();
      await page.locator('#claude-connection-status', { hasText: 'Finish sign-in in your browser' }).waitFor();
      owner.signedIn();
      await page.locator('#claude-connection-status', { hasText: 'Claude Code is signed in.' }).waitFor();
      await page.getByRole('button', { name: 'Back to your models' }).click();
      await saved('Claude').getByText('Saved · 1,000,000').waitFor();
      assert.equal(await page.locator('.saved-model-connection .settings-note-warn').count(), 0);
    });
  });

test('a refused key says so on every try, and its button opens that connection to enter a new one',
  { timeout: TEST_TIMEOUT_MS }, async () => {
    await journey(async (played) => {
      const { owner, page } = played;
      owner.connections = [connection('claude_runtime', 'Claude', 'subscription'), connection('second', 'Second', 'api')];
      const says = 'The service refused this connection’s key. Enter a new key in Settings, then retry. Saved work is kept.';
      await failsOnEveryTry(played, { marker: '[key]', picture: 'key-refused', says, boxSays: says });
      await page.getByRole('button', { name: 'Open Settings', exact: true }).click();
      await page.getByText('Using Second. Connection settings are shared by its models.').waitFor();
      await page.locator('#provider-credential').waitFor();
      await shot(page, 'key-refused-connection');
    });
  });

test('a request the service refused while the key is good asks for no new key, and Settings marks nothing',
  { timeout: TEST_TIMEOUT_MS }, async () => {
    await journey(async (played) => {
      const { owner, page } = played;
      owner.connections = [connection('claude_runtime', 'Claude', 'subscription'), connection('second', 'Second', 'api')];
      const says = 'The service refused this request: its content check stopped it. Reword your message, or choose ' +
        'another model for this chat. Saved work is kept.';
      await failsOnEveryTry(played, { marker: '[refused]', picture: 'request-refused', says, boxSays: says });
      assert.equal(await page.getByRole('button', { name: 'Open Settings', exact: true }).count(), 0);
      assert.doesNotMatch(await page.locator('.retry-card').innerText(), /key/);
    });
  });

test('Settings marks a saved account that nobody is signed in to, before anything is asked of it',
  { timeout: TEST_TIMEOUT_MS }, async () => {
    await journey(async ({ owner, page }) => {
      owner.connections = [connection('claude_runtime', 'Claude', 'subscription')];
      owner.claude = { signed_in: false, login_pending: false };
      await page.locator('#home-settings-btn').click();
      const saved = page.locator('.saved-model-connection');
      await saved.getByText('You’re not signed in to Claude.').waitFor();
      await shot(page, 'signed-out-marked-in-settings');
      await saved.getByRole('button', { name: 'Sign in to Claude', exact: true }).click();
      await page.getByRole('button', { name: 'Sign in with Claude Code' }).waitFor();
    });
  });

test('a used-up allowance says when it resets on the player’s clock, or where to look, on every try',
  { timeout: TEST_TIMEOUT_MS }, async () => {
    // The same reset, written as each player's system writes a date and time, in their own time zone. Edge on
    // Windows writes it as the computer it runs on does, whatever language a test asks for. There the weekday,
    // day, month and time still have to be the right ones, in whatever order that computer puts them.
    const exactly = said => said.replace(/[.*+?^${}()|[\]\\]/g, '\\$&').replace(/\s/g, '\\s');
    const anyOrder = parts => parts.map(part =>
      `(?=.*(?<![\\p{L}\\d:])${exactly(part)}(?![\\p{L}\\d:]).*\\. Retry then)`).join('') + '.*';
    const PARTS = [{ weekday: 'long' }, { day: 'numeric' }, { month: 'long' }, { hour: 'numeric', minute: '2-digit' }];
    for (const [locale, timezoneId, written] of [
      ['en-US', 'America/New_York', ([weekday, day, month, time]) => `${weekday}, ${month} ${day} at ${time}`],
      ['en-AU', 'Australia/Brisbane', ([weekday, day, month, time]) => `${weekday},? ${day} ${month} at ${time}`],
    ]) await journey(async (played) => {
      // Each part by itself, first as the asked language writes it and then as this browser does.
      const [asked, own] = await played.page.evaluate(([at, language, timeZone, wanted]) =>
        [language, undefined].map(writer => wanted.map(options =>
          new Date(at * 1000).toLocaleString(writer, { timeZone, ...options }))),
      [RESETS_AT, locale, timezoneId, PARTS]);
      const followsTheTest = await played.page.evaluate(language => {
        const writes = writer => new Date(0).toLocaleString(writer, { dateStyle: 'full', timeStyle: 'short' });
        return writes(undefined) === writes(language);
      }, locale);
      const time = followsTheTest ? written(asked.map(exactly)) : anyOrder(own);
      await failsOnEveryTry(played, { marker: '[limit-told]', picture: `allowance-reset-told-${locale}`,
        says: 'It resets in 3 days.', boxSays: new RegExp(`is used up\\. It resets on ${time}\\. Retry then, or`, 'u') });
    }, { locale, timezoneId });
    await journey(async (played) => {
      await failsOnEveryTry(played, { marker: '[limit]', picture: 'allowance-reset-not-told',
        says: "The provider didn't say when it resets",
        boxSays: 'The provider didn’t say when it resets; your account page with the provider can show it.' });
      assert.doesNotMatch(await played.page.locator('.retry-card').innerText(), /It resets/);
    });
  });

test('switching away: a late reply and a late history read from the other campaign stay with it',
  { timeout: TEST_TIMEOUT_MS }, async () => {
    await journey(async ({ owner, page, ui }) => {
      await openCampaign(page, ui, 'Greyhook');
      await send(ui, '[late] I wait for the tide.');
      await owner.working('Greyhook');
      await ui.stop.waitFor();
      await ui.home.click();
      await openCampaign(page, ui, 'Saltmarsh');
      assert.equal(await ui.stop.isVisible(), false, "Greyhook's running reply does not show Stop here");
      owner.release('Greyhook');
      await owner.settled('Greyhook');
      await send(ui, 'I light a lantern.');
      await ui.story.getByText('The Game Master answers: I light a lantern.').waitFor();
      assert.equal(await ui.story.getByText('I wait for the tide').count(), 0, "Greyhook's reply never lands here");
      assert.equal(await ui.title.innerText(), 'Saltmarsh');

      // Reopen Greyhook but hold its history read, switch back, then let the read arrive late.
      await ui.home.click();
      const lateRead = owner.gate('session_history_page', { sessionId: owner.campaign('Greyhook').session_id });
      await ui.campaign('Greyhook').click();
      await lateRead.arrived;
      await ui.home.click();
      await openCampaign(page, ui, 'Saltmarsh');
      lateRead.release();
      await lateRead.answered;
      await delivered(page);
      await ui.story.getByText('The Game Master answers: I light a lantern.').waitFor();
      assert.equal(await ui.title.innerText(), 'Saltmarsh');
      assert.equal(await ui.story.getByText('I wait for the tide').count(), 0);

      await ui.home.click();
      await openCampaign(page, ui, 'Greyhook');
      await ui.story.getByText('The Game Master answers: I wait for the tide.').waitFor();
      assert.equal(await ui.story.getByText('The Game Master answers: I wait for the tide.').count(), 1);
      await shot(page, 'switch-late-reply-in-its-campaign');
      assert.equal(await ui.stop.isVisible(), false);
    });
  });

test('reopen: an interrupted turn keeps its message and Retry after the window is reopened',
  { timeout: TEST_TIMEOUT_MS }, async () => {
    await journey(async ({ owner, context, page, ui }) => {
      await openCampaign(page, ui, 'Greyhook');
      await send(ui, '[fail] I climb the stair.');
      await ui.retry.waitFor();
      await page.close();

      const reopened = await openSylvia(context);
      const again = controls(reopened.page);
      await again.campaign('Greyhook').click();
      await again.title.filter({ hasText: 'Greyhook' }).waitFor();
      await again.retry.waitFor();
      await again.story.getByText('[fail] I climb the stair.').waitFor();
      assert.equal(await again.composer.isEnabled(), true, 'the reopened message box stays open beside Retry');
      await shot(reopened.page, 'reopen-retry-kept');
      await again.retry.click();
      await again.story.getByText('The Game Master answers: I climb the stair.').waitFor();
      await again.retry.waitFor({ state: 'detached' });
      assert.equal(count(owner, 'submit_session_input'), 1, 'nothing was resent on reopen');
      assert.deepEqual(reopened.errors, []);
    });
  });

// Press `key` until `locator` has focus; returns the number of presses, or fails after `limit`.
async function pressUntilFocused(page, key, locator, limit = 8) {
  for (let presses = 1; presses <= limit; presses++) {
    await page.keyboard.press(key);
    if (await locator.evaluate(element => element === document.activeElement).catch(() => false)) return presses;
  }
  assert.fail(`${key} did not reach the control within ${limit} presses`);
}

const runningAnimations = page => page.evaluate(() => document.getAnimations()
  .filter(animation => animation.playState === 'running' && animation.constructor.name === 'CSSAnimation')
  .map(animation => animation.animationName));

// Wait until keyboard focus is on `locator` (a state wait): the page moves it after the control
// that had it is disabled, hidden or removed, never leaving it on the page itself.
const focusMovesTo = (page, locator, label) => locator.evaluate(element => new Promise((resolve, reject) => {
  const started = performance.now();
  const check = () => {
    if (document.activeElement === element) return resolve();
    if (performance.now() - started > 4000) {
      return reject(new Error(`focus is on ${document.activeElement?.id || document.activeElement?.tagName}`));
    }
    requestAnimationFrame(check);
  };
  check();
})).catch(error => assert.fail(`${label}: ${error.message}`));

test('keyboard: focus stays in or moves to a useful control after opening, Send, Stop and Manual Retry (#221)',
  { timeout: TEST_TIMEOUT_MS }, async () => {
    await journey(async ({ page, ui }) => {
      await ui.campaign('Greyhook').focus();
      await page.keyboard.press('Enter');
      await ui.title.filter({ hasText: 'Greyhook' }).waitFor();
      await enabled(page, ui.composer);
      await focusMovesTo(page, ui.composer, 'opening a campaign from Home');
      await page.keyboard.type('[hold] I listen at the door.');
      await page.keyboard.press('Enter');
      await ui.stop.waitFor();
      // The message box keeps focus while the Game Master works: a message typed now waits its turn.
      await focusMovesTo(page, ui.composer, 'Send while the Game Master works');
      await pressUntilFocused(page, 'Tab', ui.stop, 15);
      assert.equal(await focusShown(ui.stop), true, 'Stop shows its keyboard focus');
      await page.keyboard.press('Space');
      await ui.status.filter({ hasText: 'Stopped' }).waitFor();
      await focusMovesTo(page, ui.composer, 'Stop');

      await page.keyboard.type('[fail] I open the door.');
      await page.keyboard.press('Enter');
      await ui.retry.waitFor();
      // The message box stays open after a failure; Retry is just before it.
      await focusMovesTo(page, ui.composer, 'a failed reply');
      await pressUntilFocused(page, 'Shift+Tab', ui.retry, 15);
      assert.equal(await focusShown(ui.retry), true, 'Manual Retry shows its keyboard focus');
      await page.keyboard.press('Enter');
      await ui.story.getByText('The Game Master answers: I open the door.').waitFor();
      await enabled(page, ui.composer);
      await focusMovesTo(page, ui.composer, 'Manual Retry');
      // Tab order still runs through the message box, which shows its focus.
      let presses = 0;
      while (await page.evaluate(() => Boolean(document.activeElement?.closest('.input-composer')))) {
        assert.ok(++presses <= 10, 'Shift+Tab leaves the message area');
        await page.keyboard.press('Shift+Tab');
      }
      const unfocused = await focusLook(ui.composer);
      await pressUntilFocused(page, 'Tab', ui.composer, presses + 2);
      assert.equal(await focusShown(ui.composer, unfocused), true, 'the message box shows its focus');
    });
  });

test('narrow layout: Stop and Retry fit a phone-width window through the Story pane',
  { timeout: TEST_TIMEOUT_MS }, async () => {
    await journey(async ({ page, ui }) => {
      await ui.campaign('Greyhook').click();
      await ui.title.filter({ hasText: 'Greyhook' }).waitFor();
      await page.locator('#view-switch').getByRole('button', { name: 'Story' }).click();
      await enabled(page, ui.composer);
      await send(ui, '[hold] I listen at the door.');
      await ui.stop.waitFor();
      for (const [name, control] of [['Stop', ui.stop], ['message box', ui.composer]]) {
        const { box, inside, sideways } = await placement(page, control);
        assert.ok(inside, `${name} is inside the window: ${JSON.stringify(box)}`);
        assert.equal(sideways, false, 'the page does not scroll sideways');
      }
      const stopBox = await ui.stop.boundingBox();
      assert.ok(stopBox.width >= 24 && stopBox.height >= 24, 'Stop is at least 24 by 24 pixels');
      await shot(page, 'narrow-working');
      await ui.stop.click();
      await ui.status.filter({ hasText: 'Stopped' }).waitFor();
      await send(ui, '[fail] I open the door.');
      await ui.retry.waitFor();
      await ui.retry.scrollIntoViewIfNeeded();
      const { box, inside, sideways } = await placement(page, ui.retry);
      assert.ok(inside, `Manual Retry is inside the window: ${JSON.stringify(box)}`);
      assert.equal(sideways, false);
      assert.ok(box.height >= 24, 'Manual Retry is at least 24 pixels tall');
      await shot(page, 'narrow-retry');
      await ui.retry.click();
      await ui.story.getByText('The Game Master answers: I open the door.').waitFor();
    }, { viewport: { width: 390, height: 844 } });
  });

test('reduced motion: the working indicator animates only when motion is allowed',
  { timeout: TEST_TIMEOUT_MS }, async () => {
    const working = {};
    for (const reducedMotion of ['no-preference', 'reduce']) {
      await journey(async ({ owner, page, ui }) => {
        await openCampaign(page, ui, 'Greyhook');
        await send(ui, '[hold] I listen at the door.');
        await owner.working('Greyhook');
        await ui.stop.waitFor();
        await delivered(page);
        working[reducedMotion] = await runningAnimations(page);
        await ui.stop.click();
        await ui.status.filter({ hasText: 'Stopped' }).waitFor();
      }, { reducedMotion });
    }
    assert.ok(working['no-preference'].length > 0, 'the check sees the working animation when motion is allowed');
    assert.deepEqual(working.reduce, [], 'nothing animates while the GM works under reduced motion');
  });

// Every element is held to the minimum in every theme.
test('themes: interruption and recovery text and controls keep readable contrast in each theme',
  { timeout: 120000 }, async () => {
    for (const theme of THEMES) {
      await journey(async ({ page, ui }) => {
        assert.equal(await page.locator('body').getAttribute('data-theme'), theme);
        const readable = async (name, element, minimum = 4.5) => {
          const ratio = await contrast(element);
          assert.ok(ratio >= minimum, `${theme}: ${name} contrast ${ratio.toFixed(2)} is at least ${minimum}`);
        };
        await openCampaign(page, ui, 'Greyhook');
        await send(ui, '[hold] I listen at the door.');
        await ui.stop.waitFor();
        await readable('Stop', ui.stop, 3);
        await ui.stop.click();
        await ui.status.filter({ hasText: 'Stopped' }).waitFor();
        await readable('status line', ui.status);
        await send(ui, '[fail] I open the door.');
        await ui.retry.waitFor();
        await readable('Retry notice', ui.story.locator('.retry-card > div').first());
        await readable('Manual Retry', ui.retry);
        await readable('your message', ui.story.getByText('[fail] I open the door.'));
        await shot(page, `theme-${theme}-retry`);
        await ui.retry.click();
        const answer = ui.story.getByText('The Game Master answers: I open the door.');
        await answer.waitFor();
        await readable('the reply', answer);
      }, { theme });
    }
  });
