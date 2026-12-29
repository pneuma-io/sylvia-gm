// The rules-update review with a stand-in owner: the corrections to characters are shown before the
// update and again after it, as text.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const { chromium } = require('playwright');
const { frontendFile } = require('./frontend_sources.cjs');

const preview = {
  campaign_id: 'running',
  campaign_name: 'The Stormy Crossing',
  candidate_id: 'new',
  expected_revision: 4,
  expected_lock_id: 'lock',
  current_label: 'Ship 1',
  selected_label: 'Ship 3',
  changes: [],
  conflicts: [],
  compatible: true,
  recovery: 'One way.',
  confirmation: 'c'.repeat(64),
  corrections: [
    { name: 'Pim', reason: 'Cooks started with <b>one</b> rope too few.', version: '3', applied: true },
    {
      name: 'Oda',
      reason: 'Cooks started with <b>one</b> rope too few.',
      version: '3',
      applied: false,
      why: 'The value was changed in play.',
    },
  ],
};

async function review(page, shown) {
  // `crypto.randomUUID` needs a secure page.
  await page.goto('https://sylvia.test/');
  for (const file of ['dom.js', 'campaign-rules-update.js'])
    await page.addScriptTag({ content: String(frontendFile(file)) });
  await page.evaluate((result) => {
    const bridge = {
      campaign_rules_update_options: async () => ({
        current_label: 'Ship 1',
        candidates: [{ candidate_id: 'new', label: 'Ship 3', closure_sha256: 'a'.repeat(64) }],
      }),
      preview_campaign_rules_update: async () => result,
      adopt_campaign_rules_update: async () => ({ resulting_revision: 5 }),
    };
    const card = window.SylviaCampaignRulesUpdate.mount({
      root: document.getElementById('root'),
      bridge: () => bridge,
      campaign: () => 'running',
      adopted: async () => {
        card.reset();
        if (window.refreshFails) throw new Error('The display could not be refreshed.');
      },
    });
    window.card = card;
  }, shown);
  const at = (name) => page.locator(`[data-rules="${name}"]`);
  await at('load').click();
  await at('preview').click();
  await at('adopt').waitFor({ state: 'visible' });
  return at;
}

test('the review and the finished update say which characters are corrected', async () => {
  const browser = await chromium.launch({
    headless: true,
    channel: process.platform === 'win32' ? 'msedge' : undefined,
  });
  try {
    const page = await browser.newPage();
    page.setDefaultTimeout(8000);
    await page.route('https://sylvia.test/', (route) =>
      route.fulfill({ contentType: 'text/html', body: '<div id="root"></div>' }),
    );
    const at = await review(page, preview);
    const words = async (name) => (await at(name).innerText()).replace(/\s*\n\s*/g, '\n');
    const oneWay = "After this update, your saved campaigns can't be opened in Sylvia 0.4.2.";
    const left = 'Left as it is\nOda: Cooks started with <b>one</b> rope too few. The value was changed in play.';
    const pim = 'Pim: Cooks started with <b>one</b> rope too few.\n';
    assert.ok((await words('review')).includes(`Will be corrected on your characters\n${pim}${left}`));
    assert.ok((await words('review')).includes(oneWay));
    assert.match(await words('status'), /apart from the changes listed/);
    assert.match(await words('saved'), /apart from the changes listed/);
    await at('adopt').click();
    await at('done').waitFor({ state: 'visible' });
    assert.equal(await words('done'), `Corrected on your characters\n${pim}${left}`);
    assert.match(await words('saved'), /apart from the changes listed/);
    assert.equal(await at('review').isVisible(), false);
    await page.evaluate(() => window.card.reset());
    assert.equal(await at('done').isVisible(), false);

    // The update is taken, but the campaign's display can't be refreshed: the card still says what changed.
    const stale = await review(page, preview);
    await page.evaluate(() => (window.refreshFails = true));
    await stale('adopt').click();
    await stale('done').waitFor({ state: 'visible' });
    assert.match(await words('status'), /Reopen this campaign to refresh its display/);
    assert.match(await words('saved'), /apart from the changes listed/);

    const moved = { ...preview, corrections: undefined };
    moved.saved_values = { updated: ['Pim', 'Tess'], left: [{ name: 'Oda', fault: 'state.ropes: no value' }] };
    const update = 'The new rules also bring these characters up to date: Pim, Tess.\n';
    const couldnt =
      "Left as it is\nOda: The new rules couldn't bring this character up to date. Oda plays on as before. ";
    const kept = `${couldnt}Ask the Builder to fix the ruleset; taking its next version tries again.`;
    const step = await review(page, moved);
    assert.ok((await words('review')).includes(update + kept));
    assert.equal((await words('review')).includes('state.ropes'), false);
    assert.ok((await words('review')).includes(oneWay));
    assert.match(await words('status'), /apart from the changes listed/);
    await step('adopt').click();
    await step('done').waitFor({ state: 'visible' });
    assert.equal(await words('done'), update + kept);

    moved.saved_values.came_with_sylvia = true;
    await review(page, moved);
    assert.ok((await words('review')).includes(`${update}${couldnt}Use Report a problem.`));

    const plain = await review(page, { ...preview, corrections: undefined });
    assert.equal(await page.locator('[data-rules="review"] h4').count(), 1);
    assert.equal((await plain('review').innerText()).includes('0.4.2'), false, 'nothing was changed on a character');
    assert.match(await plain('status').innerText(), /Compatible with unchanged saved values/);
    assert.equal(await plain('saved').innerText(), 'Saved progress stays unchanged.');
    await plain('adopt').click();
    await page.waitForFunction(() =>
      document.querySelector('[data-rules="status"]').textContent.startsWith('Rules updated'),
    );
    assert.equal(await plain('done').isVisible(), false);
  } finally {
    await browser.close();
  }
});
