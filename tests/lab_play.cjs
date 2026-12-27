// Plays whole fights on the built Combat Lab page (cargo xtask lab), as a visitor would: only by
// using controls the page offers, chosen by a seeded draw. It fails if the page refuses anything it
// offered (but for the causes the try-everything record already holds against the fight's Ruleset), if a turn never comes back, or if the plays don't include a win and a loss.
//
//   node tests/lab_play.cjs PAGE PLAYS [SHOTS]
//
// Saved campaigns are kept too, for tests/lab_page.cjs: the first fight as it opened and in the
// middle, and the end of a won and of a lost one.
//
// PLAYS gets one file per fight: every call the page's engine answered, in order, with its reply, for
// crates/sylvia-lab/tests/sameness.rs. SHOTS gets screenshots. LAB_BROWSER names the browser:
// chromium, chrome, msedge, firefox or webkit (default: msedge on Windows, chromium elsewhere).
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const playwright = require('playwright');
const { POLICY, serve } = require('./lab_server.cjs');

const [page_, plays, shots] = process.argv.slice(2);
assert.ok(page_ && plays, 'usage: node tests/lab_play.cjs PAGE PLAYS [SHOTS]');
const ROOT = path.resolve(page_);
const FIGHTS = Number(process.env.LAB_FIGHTS || 12);
const AT_ONCE = Math.min(6, Math.max(3, os.availableParallelism() - 2));
const PLAYS_IN_A_FIGHT = 160;

/** The refusals of offered controls that the try-everything check has on record for this fight's Ruleset. */
function recordedRefusals() {
  const read = (file) => JSON.parse(fs.readFileSync(file, 'utf8'));
  const { url } = read(path.join(ROOT, 'lab.json')).files.find((file) => file.name === 'fight');
  const record = read(path.join(__dirname, '../crates/sylvia-owner/tests/try_everything/ratchet.json'));
  const causes = record.packages[read(path.join(ROOT, url)).package]?.causes || {};
  return new Set([...(causes.offered_refused || []), ...(causes.checked_then_refused || [])]);
}

/** Why a reply refused what the page asked for, if it did. */
const refusal = ({ method, reply }) =>
  reply.ok ? (method === 'execute_action_sequence' && reply.result?.error) || '' : reply.error.message;

/**
 * A check of the buttons sent just as the enemy's turn ended, which the page then made again on the new
 * state and had answered. One that was never made again is a refusal like any other.
 */
const askedAgain = (call, later) =>
  call.method === 'player_action_availability' &&
  call.reply.error?.code === 'stale_revision' &&
  later.some(
    ({ method, params, reply }) =>
      method === call.method && reply.ok && params.expectedRevision > call.params.expectedRevision,
  );

/** A small seeded draw, so a failing fight plays again. @param {number} seed */
function draw(seed) {
  let state = seed >>> 0;
  return (/** @type {number} */ below) => {
    state = (Math.imul(state ^ (state >>> 15), 0x2c1b3c6d) + 0x9e3779b9) >>> 0;
    return ((state ^ (state >>> 12)) >>> 0) % below;
  };
}

/** The worker, writing down each call it answers. */
function recordingWorker() {
  const source = fs.readFileSync(path.join(ROOT, 'worker.js'), 'utf8');
  const reads = "return JSON.parse(new TextDecoder().decode(files.get('reply.json').data));";
  assert.equal(source.split(reads).length, 2, 'the worker reads each reply in one place');
  return `${source}\nself.saved = () => files.get('fight.sqlite3').data;\n`.replace(
    reads,
    // As the engine wrote it: JavaScript would drop the point from 5.0.
    "const text = new TextDecoder().decode(files.get('reply.json').data); " +
      '(self.calls ||= []).push(JSON.stringify({ method, params, reply: text })); ' +
      "if (method === 'execute_action_sequence') self.lastRun = text; " +
      'return JSON.parse(text);',
  );
}

/** Before the page's scripts: `labWaiting` counts the page's calls that have no answer yet. */
function countCalls() {
  const w = /** @type {any} */ (window);
  let invoke;
  w.labWaiting = 0;
  Object.defineProperty(w, '__sylviaBrowserInvoke', {
    get: () => invoke,
    set: (send) => {
      invoke = async (method, params) => {
        w.labWaiting += 1;
        try {
          return await send(method, params);
        } finally {
          w.labWaiting -= 1;
        }
      };
    },
  });
}

const map = (page) => page.locator('.ruleset-map-panel');
const ended = (page) => page.locator('#lab-ending').isVisible();

/** The page has drawn what it last read and nothing is running. */
async function settled(page) {
  await page.waitForFunction(
    () => {
      const w = /** @type {any} */ (window);
      // Six fights start at once here. On a busy machine that takes longer than the page thinks it
      // should, so do what it offers a visitor.
      const wait = document.getElementById('lab-wait');
      if (wait?.offsetParent) wait.click();
      else if (document.body.classList.contains('lab-cannot-run')) return true;
      const busy =
        w.labWaiting > 0 ||
        w.SylviaState.state.sequencePending ||
        /is responding|Sending your last action|Running|Streaming/.test(document.body.innerText) ||
        document.body.classList.contains('lab-starting');
      if (busy) w.labQuiet = 0;
      else w.labQuiet ||= performance.now();
      return w.labQuiet && performance.now() - w.labQuiet > 800;
    },
    null,
    { timeout: 180000, polling: 100 },
  );
  assert.equal(await page.locator('.lab-cannot-run').count(), 0, 'the page can run the fight');
}

/** The page has its answer to the last thing pressed: whether the action can be taken, and why not. */
async function answered(page) {
  await page.evaluate(() => /** @type {any} */ (window.labAnswered = 0));
  await page.waitForFunction(
    () => {
      const w = /** @type {any} */ (window);
      if (w.labWaiting > 0) w.labAnswered = 0;
      else w.labAnswered ||= performance.now();
      return w.labAnswered && performance.now() - w.labAnswered > 300;
    },
    null,
    { timeout: 60000, polling: 50 },
  );
}

/** The choices a visitor could press on the map now, other than End turn. */
const choices = (page) =>
  map(page)
    .locator('[data-tactical-action]')
    .evaluateAll((buttons) =>
      buttons
        .map((button, index) => ({
          index,
          name: [button.dataset.tacticalAction, button.dataset.castSpell].filter(Boolean).join(':'),
          // The label names the weapon in hand, so one hero's refusal isn't the other's.
          key: `${button.dataset.tacticalAction} ${button.innerText.trim()}`,
          group: button.closest('[data-action-group]')?.dataset.actionGroup,
          off: button.disabled || button.getAttribute('aria-disabled') === 'true' || !button.getClientRects().length,
        }))
        .filter((choice) => !choice.off),
    );

/** The living enemies' places among the tokens `aimed` clicks, the nearest to whoever's turn it is first. */
const nearestEnemies = (creatures) =>
  creatures.evaluateAll((tokens) => {
    const middle = (token) => {
      const box = token.getBoundingClientRect();
      return [box.x + box.width / 2, box.y + box.height / 2];
    };
    const actor = document.querySelector('.ruleset-map-panel [data-tactical-entity].actor');
    const [x, y] = actor ? middle(actor) : [0, 0];
    return tokens
      .map((token, index) => ({ index, tone: token.dataset.tone, at: middle(token) }))
      .filter(({ tone }) => tone === 'hostile')
      .sort((a, b) => Math.hypot(a.at[0] - x, a.at[1] - y) - Math.hypot(b.at[0] - x, b.at[1] - y))
      .map(({ index }) => index);
  });

/**
 * Aim the chosen action: at each creature, then at a few places. Playing to win, only at the
 * enemies. The commit button once it is on.
 */
async function aimed(page, choice, pick, toWin) {
  const strip = map(page).locator('.map-commit-strip .ruleset-panel-action:enabled:not(.map-end-turn)').first();
  // Not at the dead: the map marks them, and a visitor has no reason to. Someone who is only down isn't marked.
  const creatures = map(page).locator('[data-tactical-entity]:not([data-defeated])');
  const board = map(page).locator('svg, canvas').first();
  const all = choice.group === 'move' ? 0 : await creatures.count();
  const first = pick(all || 1);
  const order = toWin
    ? await nearestEnemies(creatures)
    : Array.from({ length: all }, (_, index) => (first + index) % all);
  const count = order.length;
  // What the character does to itself needs no aim.
  const tries = choice.group === 'self' ? 0 : count + 4;
  for (let at = 0; at < tries; at += 1) {
    if (await strip.count()) return strip;
    if (at < count) {
      await creatures
        .nth(order[at])
        .click({ timeout: 5000 })
        .catch(() => {});
    } else {
      const box = await board.boundingBox();
      if (box)
        await page.mouse.click(box.x + box.width * (0.1 + pick(80) / 100), box.y + box.height * (0.1 + pick(80) / 100));
    }
    await answered(page);
  }
  return (await strip.count()) ? strip : null;
}

/** What the page says of the enemies' health. */
const enemies = (page) =>
  page
    .locator('[data-panel-entity][data-tone="hostile"] .ladder-name')
    .evaluateAll((names) => names.map((name) => name.textContent).join('\n'));

/** Why the queue's last run stopped at a refused step, if it did. */
const lastRefusal = (page) =>
  page.workers()[0].evaluate(() => {
    const run = JSON.parse(/** @type {any} */ (self).lastRun || 'null');
    return (run && (run.ok ? run.result.error : run.error.message)) || '';
  });

/** Run the queue, when what was pressed went into it. */
async function runQueue(page) {
  const show = map(page).getByRole('button', { name: 'Show queue' });
  if (!(await show.count())) return;
  await show.first().click();
  const run = page.locator('[data-sequence-run]:enabled').first();
  await run.waitFor({ timeout: 20000 });
  await run.click();
  await settled(page);
  await page.locator('[role="tab"]', { hasText: 'Character' }).first().click();
}

/** Keep the campaign as it is now. */
async function keep(page, name) {
  const [worker] = page.workers();
  await worker.evaluate(async (name) => {
    const { saved } = /** @type {any} */ (self);
    await fetch(`/${name}`, { method: 'POST', body: saved() });
  }, name);
}

/** Every call the page's engine has answered. A long fight's are too much to hand over in one message. */
async function answers(page) {
  const [worker] = page.workers();
  const name = `calls-${Math.random().toString(36).slice(2)}.json`;
  await worker.evaluate(async (name) => {
    const calls = /** @type {any} */ (self).calls.flatMap((call, index) => (index ? [',', call] : [call]));
    await fetch(`/${name}`, { method: 'POST', body: new Blob(['[', ...calls, ']']) });
  }, name);
  const file = path.join(plays, name);
  const calls = JSON.parse(fs.readFileSync(file, 'utf8'));
  fs.unlinkSync(file);
  return calls;
}

/** One fight to its end. */
async function play(browser, origin, dice, recorded) {
  const context = await browser.newContext({ viewport: { width: 1600, height: 900 } });
  const page = await context.newPage();
  const errors = [];
  const did = [];
  // What the page refused once: a visitor wouldn't try it again, and the test has it already.
  const refusedKeys = new Set();
  // What was refused for the distance: worth another try next turn.
  const tooFar = new Set();
  // What had nothing to aim at since the last thing done.
  const unaimed = new Set();
  let pressed = '';
  // What has hurt an enemy, whoever did it.
  const worked = new Set();
  page.setDefaultTimeout(20000);
  page.setDefaultNavigationTimeout(60000);
  page.on('pageerror', (error) => errors.push(`page error: ${error.message}`));
  page.on('console', (message) => {
    if (message.type() === 'error') errors.push(`console: ${message.text()}`);
  });
  await page.addInitScript(countCalls);
  await page.route('**/worker.js', (route) =>
    route.fulfill({
      contentType: 'text/javascript',
      body: recordingWorker(),
      headers: { 'Content-Security-Policy': POLICY },
    }),
  );
  const pick = draw(dice);
  try {
    await page.goto(`${origin}/?dice=${dice}`);
    await settled(page);
    if (shots && dice === 1) await page.screenshot({ path: path.join(shots, 'opened.png') });
    if (dice === 1) await keep(page, 'opened.sqlite3');
    while (did.length < PLAYS_IN_A_FIGHT && !(await ended(page))) {
      // The enemy's turn waits for the player after a fallen hero's own turn has passed.
      const goOn = page.locator('.whats-next-card').getByRole('button', { name: 'Go on' });
      if (await goOn.isVisible()) {
        assert.equal(
          (await page.locator('.whats-next-card').innerText()).split('\n')[0],
          'The next turn waits for you.',
        );
        if (shots) await page.screenshot({ path: path.join(shots, `waits-${dice}.png`) });
        did.push('go on');
        pressed = '';
        tooFar.clear();
        await goOn.click();
        await settled(page);
        continue;
      }
      let open = (await choices(page)).filter(
        ({ key }) => ![refusedKeys, tooFar, unaimed].some((keys) => keys.has(key)),
      );
      // Every other fight only attacks, at the nearest enemy and first with what has hurt one before,
      // and otherwise ends the turn, so some are won.
      const eager = dice % 2 === 0;
      if (eager) {
        const attacks = open.filter((choice) => choice.name.startsWith('attack-'));
        const hits = attacks.filter((choice) => worked.has(choice.key));
        open = hits.length ? hits : attacks;
      }
      const end = map(page).locator('.map-end-turn:enabled').first();
      // One draw in four ends the turn, and so does having nothing else to press.
      if (!open.length || (!eager && !pick(4))) {
        assert.ok(await end.count(), 'End turn is there when nothing else is');
        did.push('end turn');
        pressed = '';
        tooFar.clear();
        await end.click();
      } else {
        const choice = open[pick(open.length)];
        await map(page).locator('[data-tactical-action]').nth(choice.index).click();
        await answered(page);
        const button = await aimed(page, choice, pick, eager);
        if (!button) {
          unaimed.add(choice.key);
          continue;
        }
        did.push(`${choice.name}: ${(await button.innerText()).trim().replace(/\s+/g, ' ')}`);
        pressed = choice.key;
        await button.click();
      }
      unaimed.clear();
      const before = await enemies(page);
      await settled(page);
      await runQueue(page);
      const refusedFor = pressed && (await lastRefusal(page));
      if (/ ft away/.test(refusedFor)) tooFar.add(pressed);
      else if (refusedFor) refusedKeys.add(pressed);
      else if (pressed && (await enemies(page)) !== before) worked.add(pressed);
      if (dice === 1 && did.length === 3) await keep(page, 'middle.sqlite3');
      if (shots && dice === 1)
        await page.screenshot({ path: path.join(shots, `play-${String(did.length).padStart(2, '0')}.png`) });
    }
    assert.ok(await ended(page), 'the fight ended');
    // The fight can end in the step before a turn that would wait. No fight here may do it, so the page is
    // given the card.
    const offered = await page.evaluate(() => {
      const card = document.createElement('div');
      card.className = 'story-card whats-next-card';
      card.textContent = 'Go on';
      document.getElementById('chronology')?.append(card);
      const shows = () => card.getClientRects().length > 0;
      const over = shows();
      document.body.classList.remove('lab-ended');
      const before = shows();
      document.body.classList.add('lab-ended');
      card.remove();
      return { before, over };
    });
    assert.deepEqual(offered, { before: true, over: false }, 'a fight that has ended lets no turn begin');
    const calls = await answers(page);
    const parsed = calls.map(({ method, params, reply }) => ({ method, params, reply: JSON.parse(reply) }));
    const ending = parsed.filter((call) => call.method === 'fight_ending').pop().reply.result;
    await keep(page, `${ending}.sqlite3`);
    const refused = [];
    const known = new Set();
    for (const [index, call] of parsed.entries()) {
      if (!refusal(call) || askedAgain(call, parsed.slice(index + 1))) continue;
      // The record writes every number as # and keeps the first 300 characters.
      const said = refusal(call).replace(/\d[\d.]*/g, '#');
      const cause = said.length > 300 ? `${said.slice(0, 300)}…` : said;
      if (recorded.has(cause)) known.add(cause);
      else refused.push(`${call.method}: ${JSON.stringify(call.reply).slice(0, 400)}`);
    }
    if (shots) await page.screenshot({ path: path.join(shots, `ended-${ending}-${dice}.png`) });
    fs.writeFileSync(path.join(plays, `play-${dice}.json`), JSON.stringify({ dice, ending, did, calls }));
    return { dice, ending, did, refused, known, errors };
  } catch (error) {
    if (shots) await page.screenshot({ path: path.join(shots, `failed-${dice}.png`) }).catch(() => {});
    // What it takes to see why: the calls and the save.
    await answers(page)
      .then((calls) => fs.writeFileSync(path.join(plays, `failed-${dice}.json`), JSON.stringify({ dice, did, calls })))
      .then(() => keep(page, `failed-${dice}.sqlite3`))
      .catch(() => {});
    const reason = await page
      .locator('#lab-reason')
      .innerText()
      .catch(() => '');
    return {
      dice,
      ending: null,
      did,
      refused: [],
      known: [],
      errors: [...errors, reason, error.message].filter(Boolean),
    };
  } finally {
    await context.close();
  }
}

async function main() {
  fs.mkdirSync(plays, { recursive: true });
  if (shots) fs.mkdirSync(shots, { recursive: true });
  const { origin, close } = await serve(ROOT, plays);
  const name = process.env.LAB_BROWSER || (process.platform === 'win32' ? 'msedge' : 'chromium');
  const kind = name === 'firefox' || name === 'webkit' ? name : 'chromium';
  const browser = await playwright[kind].launch({ channel: kind === name ? undefined : name });
  const recorded = recordedRefusals();
  const found = { won: 0, lost: 0 };
  let wentOn = false;
  let failed = false;
  let stopped = false;
  try {
    // A few at once: most of a fight is the page waiting for the enemy.
    for (let first = 1; first <= FIGHTS && !stopped && !(found.won && found.lost); first += AT_ONCE) {
      const seeds = Array.from({ length: Math.min(AT_ONCE, FIGHTS - first + 1) }, (_, index) => first + index);
      for (const result of await Promise.all(seeds.map((dice) => play(browser, origin, dice, recorded)))) {
        const waited = result.did.filter((play) => play === 'go on').length;
        console.log(
          `fight ${result.dice}: ${result.ending || 'not finished'} after ${result.did.length} plays, ${waited} of them Go on`,
        );
        for (const cause of result.known) console.log(`  refused, on the try-everything record: ${cause}`);
        for (const problem of [...result.refused, ...result.errors]) console.log(`  ${problem}`);
        if (!result.ending || result.refused.length || result.errors.length) {
          for (const done of result.did) console.log(`    ${done}`);
          failed = true;
        }
        stopped ||= !result.ending;
        wentOn ||= waited > 0;
        if (result.ending) found[result.ending] = (found[result.ending] || 0) + 1;
      }
    }
  } finally {
    await browser.close();
    close();
  }
  console.log(JSON.stringify(found));
  assert.ok(!failed, 'every fight ended with nothing newly refused');
  assert.ok(found.won && found.lost, `a win and a loss in ${FIGHTS} fights`);
  assert.ok(wentOn, 'a turn waited for the player, and Go on let it begin');
}

main().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
