// @ts-check
// What the browser tests of a fight share: what the page shows of a creature's turn, read as the player
// reads it (the marks over the map and the map's choices), and which reply answers the player's message. Rulesets keep the turn's Action in different places; the page shows them all one way.

/**
 * Waits until the map says the acting creature's Action, Bonus Action or movement is there or spent.
 * @param {import('playwright').Page} page @param {'action' | 'bonus' | 'move'} kind @param {'on' | 'off'} state
 * @param {string} what what is waited for, for the failure's words @param {string} [text] words the mark must have
 * @returns {Promise<string>} the mark's words
 */
async function turnShows(page, kind, state, what, text = '') {
  const marks = '.ruleset-map-panel .map-turn-strip [data-econ]';
  try {
    const mark = await page.waitForFunction(
      ({ marks, kind, state, text }) =>
        [...document.querySelectorAll(marks)]
          .filter((mark) => mark.getAttribute('data-econ') === kind && mark.getAttribute('data-econ-state') === state)
          .map((mark) => mark.textContent || '')
          .find((words) => words.includes(text)),
      { marks, kind, state, text },
      { timeout: 120000 },
    );
    return /** @type {string} */ (await mark.jsonValue());
  } catch {
    const seen = await page.locator(marks).allTextContents();
    throw new Error(`timed out waiting for ${what}: the map shows ${JSON.stringify(seen)}`);
  }
}

/**
 * Waits until a choice on the map is on, or looks off and says `reason`.
 * @param {import('playwright').Page} page @param {string} id @param {'on' | 'off'} state @param {RegExp} [reason]
 */
async function choiceShows(page, id, state, reason = /^$/) {
  const choice = page.locator(`.ruleset-map-panel [data-tactical-action="${id}"]`).first();
  const seen = () =>
    choice.evaluate((button) => ({
      looks: getComputedStyle(button).borderTopStyle === 'dashed' ? 'off' : 'on',
      why: button.getAttribute('aria-description') || '',
    }));
  let last = await seen();
  for (const deadline = Date.now() + 60000; Date.now() < deadline; last = await seen()) {
    if (last.looks === state && reason.test(last.why)) return;
    await page.waitForTimeout(250);
  }
  throw new Error(`${id} is not ${state} with ${reason}: ${JSON.stringify(last)}`);
}

/**
 * Whether a command is the player's own message. The page also sends one for each step it tells, and a
 * message sent meanwhile waits for that to end.
 * @param {any} command @param {string} text
 */
function isAnswerTo(command, text) {
  return command?.method === 'submit_session_input' && JSON.stringify(command.params).includes(JSON.stringify(text));
}

module.exports = { choiceShows, isAnswerTo, turnShows };
