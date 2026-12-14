// Ready-made portraits on the page: the Party panel's tokens, the inspected character's plate and the map's
// tokens show a character's portrait when the owner names one, framed as the catalogue says, and keep their
// initials otherwise: no art, no portraits command, an image the owner can't give, or one the browser can't draw.
// Who has art is asked once per cast and each image once per art id. The SRD Lite combat projection in the
// shipped shell with a synthetic bridge and a one-pixel placeholder image (no shipped art); not native acceptance.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant, TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile } = require('./frontend_sources.cjs');
const frontend = path.resolve(__dirname, '../src-tauri/frontend');
const srd = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures/srd-lite-combat-projection.json'), 'utf8'));
// One transparent pixel, lossless WebP: a placeholder, not a portrait.
const PIXEL = 'data:image/webp;base64,UklGRhoAAABXRUJQVlA4TA0AAAAvAAAAEAcQERGIiP4HAA==';

async function open(browser) {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  loadTolerant(page);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('https://sylvia-portraits.test/**', async (route) => {
    const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    const file = path.join(frontend, name);
    if (!file.startsWith(frontend) || !fs.existsSync(file)) return route.abort();
    const body = frontendFile(name, {
      init: false,
      expose: {
        portraitsQA: [
          'state',
          'wireControls',
          'renderRulesetPanelProjection',
          'showSessionView',
          'ensureSessionActivity',
        ],
      },
    });
    await route.fulfill({
      body,
      contentType: name.endsWith('.js')
        ? 'text/javascript'
        : name.endsWith('.css')
          ? 'text/css'
          : name.endsWith('.png')
            ? 'image/png'
            : name.endsWith('.svg')
              ? 'image/svg+xml'
              : 'text/html',
    });
  });
  await page.goto('https://sylvia-portraits.test/app.html', { timeout: 30000 });
  await page.evaluate(() => {
    document.getElementById('connecting-overlay').classList.add('hidden');
    document.getElementById('session-frame').style.display = 'flex';
    window.portraitsQA.wireControls();
  });
  return { page, errors };
}

// Show the projection with the hero inspected. `portraits` is what the owner answers (null: the bridge has no
// portraits command); `images` maps an art id to the image the owner gives for it.
const show = (page, projection, portraits, images) =>
  page.evaluate(
    ([source, portraits, images]) => {
      const projection = JSON.parse(JSON.stringify(source));
      delete projection.layout;
      const api = window.portraitsQA;
      window.portraitCalls = window.portraitCalls || { cast: 0, images: {} };
      const bridge = {
        snapshot: async () => ({ revision: projection.revision }),
        campaign_panels: async () => projection,
        player_action_availability: async (c) => ({
          revision: c.expected_revision,
          results: c.requests.map(() => ({ available: true })),
        }),
      };
      if (portraits) {
        bridge.campaign_portraits = async (campaignId) => {
          window.portraitCalls.cast += 1;
          return { campaign_id: campaignId, ...portraits };
        };
        bridge.portrait_image = async (artId) => {
          window.portraitCalls.images[artId] = (window.portraitCalls.images[artId] || 0) + 1;
          return { art_id: artId, image: images[artId] ?? null };
        };
      }
      Object.assign(api.state, {
        view: 'session',
        activeCampaignId: projection.campaign_id,
        activeSessionId: 'portraits-gm',
        activeSessionRole: 'dm',
        activeSnapshot: { revision: projection.revision },
        bridge,
        campaigns: [
          {
            campaign_id: projection.campaign_id,
            display_name: 'Portraits',
            lifecycle: 'active',
            sessions: [{ session_id: 'portraits-gm', role: 'dm', status: 'active' }],
          },
        ],
      });
      api.state.characterInspection = {
        campaignId: projection.campaign_id,
        rulesetId: projection.ruleset_id || null,
        id: 'hero',
        unavailableId: null,
        expanded: [],
      };
      api.ensureSessionActivity({ sessionId: 'portraits-gm', sessionRole: 'dm', campaignId: projection.campaign_id });
      api.showSessionView();
      api.renderRulesetPanelProjection(projection);
    },
    [projection, portraits, images],
  );

// Every portrait slot on the page: which actor, whether it shows an image (drawn, with its frame), and its initials.
const slots = (page) =>
  page.evaluate(() => {
    // A drawn portrait covers at least half its slot each way: an image squeezed to nothing isn't shown.
    const covers = (img, slot) => {
      const own = slot.getBoundingClientRect();
      const box = img.getBoundingClientRect();
      return box.width >= own.width / 2 && box.height >= own.height / 2;
    };
    return Array.from(document.querySelectorAll('[data-portrait-actor]'), (slot) => {
      const img = slot.querySelector(':scope > .actor-portrait > img.actor-portrait-img');
      const initials = slot.querySelector(':scope > b, :scope > .map-token-label, :scope > .op-monogram');
      return {
        actor: slot.dataset.portraitActor,
        kind: slot.classList.contains('tactical-entity')
          ? 'map'
          : slot.classList.contains('suite-medal')
            ? 'medal'
            : slot.classList.contains('grim-plinth') || slot.classList.contains('op-art')
              ? 'plate'
              : 'token',
        drawn: Boolean(img && img.complete && img.naturalWidth > 0 && covers(img, slot)),
        position: img?.style.objectPosition || null,
        transform: img?.style.transform || null,
        label: slot.getAttribute('aria-label'),
        initialsShown: initials
          ? getComputedStyle(initials).visibility !== 'hidden'
          : getComputedStyle(slot).color !== 'rgba(0, 0, 0, 0)',
      };
    });
  });

// The slots once every image the page asked for has arrived and been drawn or dropped.
async function settled(page) {
  await page.waitForFunction(
    () => Array.from(document.querySelectorAll('.actor-portrait img')).every((img) => img.complete),
    null,
    { timeout: 10000 },
  );
  await page.evaluate(() => new Promise((resolve) => setTimeout(resolve, 50)));
  return slots(page);
}

// The hero has art; the guard has none.
const ART = {
  actors: { hero: 'srd-starter-wizard' },
  speakers: { 'Lite caster': 'srd-starter-wizard' },
  art: { 'srd-starter-wizard': { frame: { x: 0.5, y: 0.25, zoom: 1.5 } } },
};
const IMAGES = { 'srd-starter-wizard': PIXEL };

async function withBrowser(run) {
  const browser = await chromium.launch({
    headless: true,
    args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
  });
  try {
    await run(browser);
  } finally {
    await browser.close();
  }
}

test(
  'the Party panel, the character plate and the map show a portrait where the owner names one',
  { timeout: TEST_TIMEOUT_MS },
  () =>
    withBrowser(async (browser) => {
      const { page, errors } = await open(browser);
      await show(page, srd, ART, IMAGES);
      let found = await settled(page);
      const of = (actor, kind) => found.filter((slot) => slot.actor === actor && (!kind || slot.kind === kind));
      assert.ok(
        of('hero', 'token').length + of('hero', 'medal').length >= 1,
        `the hero has a Party token: ${JSON.stringify(found)}`,
      );
      assert.ok(of('hero', 'plate').length >= 1, `the inspected hero has a plate: ${JSON.stringify(found)}`);
      assert.ok(of('hero', 'map').length >= 1, `the hero has a map token: ${JSON.stringify(found)}`);
      for (const slot of of('hero')) {
        assert.ok(slot.drawn, `${slot.actor}'s ${slot.kind} shows its portrait`);
        assert.equal(slot.initialsShown, false, `${slot.actor}'s ${slot.kind} hides its initials`);
      }
      for (const slot of of('hero')) {
        assert.equal(slot.position, '50% 25%', `the hero's frame point (${slot.kind})`);
        assert.equal(slot.transform, 'scale(1.5)', `the hero's frame zoom (${slot.kind})`);
      }
      for (const slot of of('hero', 'plate')) assert.equal(slot.label, 'Lite caster: portrait');
      // A character the owner names no art for keeps its initials, on the Party panel and the map.
      assert.ok(
        of('guard', 'map').length >= 1 && of('guard').length >= 2,
        `the guard is on the page: ${JSON.stringify(found)}`,
      );
      for (const slot of of('guard'))
        assert.ok(!slot.drawn && slot.initialsShown, `the guard's ${slot.kind} keeps its initials`);

      // A redraw of the same cast asks nothing again; each image was asked for once.
      await show(page, srd, ART, IMAGES);
      found = await settled(page);
      assert.ok(
        found.filter((slot) => slot.actor === 'hero').every((slot) => slot.drawn),
        'a redraw keeps the portraits',
      );
      let calls = await page.evaluate(() => window.portraitCalls);
      assert.equal(calls.cast, 1, 'who has art is asked once for one cast');
      assert.deepEqual(calls.images, { 'srd-starter-wizard': 1 }, 'each image is asked for once');

      // A new character on the map is a new cast: asked again, and the images already here are not.
      const grown = JSON.parse(JSON.stringify(srd));
      for (const surface of grown.surfaces) {
        if (surface.data?.entities && !Array.isArray(surface.data.entities)) {
          surface.data.entities.newcomer = { ...surface.data.entities.guard, name: 'Newcomer' };
        }
      }
      await show(page, grown, ART, IMAGES);
      await settled(page);
      calls = await page.evaluate(() => window.portraitCalls);
      assert.equal(calls.cast, 2, 'a changed cast is asked about again');
      assert.deepEqual(calls.images, { 'srd-starter-wizard': 1 });
      assert.deepEqual(errors, []);
      await page.close();
    }),
);

test('without art every place keeps its initials, without an error', { timeout: TEST_TIMEOUT_MS }, () =>
  withBrowser(async (browser) => {
    const cases = [
      ['a bridge without the portraits command', null, {}],
      ['an owner that names no art', { actors: {}, speakers: {}, art: {} }, {}],
      ['an image the owner cannot give', ART, {}],
      ['an image the browser cannot draw', ART, { 'srd-starter-wizard': 'data:image/webp;base64,UklGRgAAAABXRUJQ' }],
    ];
    for (const [what, portraits, images] of cases) {
      const { page, errors } = await open(browser);
      await show(page, srd, portraits, images);
      const found = await settled(page);
      assert.ok(
        found.some((slot) => slot.actor === 'hero') && found.some((slot) => slot.kind === 'map'),
        `${what}: the slots render`,
      );
      for (const slot of found) {
        assert.ok(!slot.drawn && slot.initialsShown, `${what}: ${slot.actor}'s ${slot.kind} keeps its initials`);
      }
      assert.ok(
        found.filter((slot) => slot.kind === 'plate').every((slot) => /initials/.test(slot.label || '')),
        `${what}: the plate says initials`,
      );
      assert.deepEqual(errors, [], what);
      await page.close();
    }
  }),
);

// A speech box as the play view draws it: renderResponseBlocks puts an empty .speaker-portrait slot
// first, naming the label the box shows and, for a known speaker, the speaker's id.
const speech = (id, label) => ({
  kind: 'npc_dialogue',
  speaker_label: label,
  text: 'Words.',
  ...(id ? { speaker_id: id } : {}),
});

test(
  'speech boxes show the speaker portrait by id, then by name, and stay empty without art',
  { timeout: TEST_TIMEOUT_MS },
  () =>
    withBrowser(async (browser) => {
      const { page, errors } = await open(browser);
      await show(page, srd, ART, IMAGES);
      await settled(page);
      await page.evaluate(
        (blocks) => {
          const story = document.createElement('div');
          story.id = 'portraits-speech';
          story.innerHTML = window.SylviaPlayLoop.renderResponseBlocks(blocks, '');
          document.body.append(story);
        },
        [
          speech('hero', 'Someone else'),
          speech('', 'Lite caster'),
          speech('guard', 'Guard'),
          speech('', 'A stranger'),
          // Part of a known name, or more than it, is someone else.
          speech('', 'Lite'),
          speech('', 'Lite caster the Wise'),
          speech('', 'lite caster'),
          // A box with no label reads "Unknown speaker" and never carries an id.
          speech('', ''),
          // Even if one did, a box that names no one shows no portrait.
          speech('hero', 'Unknown speaker'),
          speech('hero', ''),
        ],
      );
      await page.waitForFunction(
        () => document.querySelectorAll('#portraits-speech .speaker-portrait img').length === 2,
        null,
        { timeout: 10000 },
      );
      await settled(page);
      const boxes = await page.evaluate(() =>
        Array.from(document.querySelectorAll('#portraits-speech .speaker-portrait'), (slot) => {
          const img = slot.querySelector(':scope > .actor-portrait > img.actor-portrait-img');
          const own = slot.getBoundingClientRect();
          const label = slot.parentElement.querySelector(':scope > .response-label').getBoundingClientRect();
          const words = slot.parentElement.querySelector(':scope > .story-text').getBoundingClientRect();
          return {
            label: slot.dataset.speakerName,
            drawn: Boolean(img && img.complete && img.naturalWidth > 0),
            art: slot.querySelector(':scope > .actor-portrait')?.dataset.art || null,
            width: Math.round(own.width),
            height: Math.round(own.height),
            transform: img?.style.transform || null,
            outside: slot.parentElement.children.length,
            text: slot.parentElement.textContent,
            // The header row: the name's middle against the portrait's, and where the words start.
            labelOffset: Math.round(label.top + label.height / 2 - (own.top + own.height / 2)),
            wordsBelow: Math.round(words.top - Math.max(own.bottom, label.bottom)),
            wordsLeft: Math.round(
              words.left - slot.parentElement.querySelector(':scope > .response-label').getBoundingClientRect().left,
            ),
            boxLeft: Math.round(words.left - own.left),
          };
        }),
      );
      // The speaker id wins over its label; a label alone finds art only when it is a whole name the owner
      // gave; a known speaker without art, an anonymous one and a partial name keep an empty slot that takes no
      // room.
      assert.deepEqual(
        boxes.map(({ label, drawn, art }) => ({ label, drawn, art })),
        [
          { label: 'Someone else', drawn: true, art: 'srd-starter-wizard' },
          { label: 'Lite caster', drawn: true, art: 'srd-starter-wizard' },
          { label: 'Guard', drawn: false, art: null },
          { label: 'A stranger', drawn: false, art: null },
          { label: 'Lite', drawn: false, art: null },
          { label: 'Lite caster the Wise', drawn: false, art: null },
          { label: 'lite caster', drawn: false, art: null },
          { label: 'Unknown speaker', drawn: false, art: null },
          { label: 'Unknown speaker', drawn: false, art: null },
          { label: 'Unknown speaker', drawn: false, art: null },
        ],
      );
      for (const box of boxes.slice(0, 2)) {
        assert.ok(
          box.width >= 32 && box.width <= 40 && box.height === box.width,
          `a round portrait: ${JSON.stringify(box)}`,
        );
        assert.equal(box.transform, 'scale(1.5)');
        // The portrait and the name share a header row, the name centred against the picture; the words start
        // below that row, flush with the portrait's left edge.
        assert.ok(Math.abs(box.labelOffset) <= 1, `name centred on the portrait: ${JSON.stringify(box)}`);
        assert.ok(box.wordsBelow >= 0, `words below the header row: ${JSON.stringify(box)}`);
        assert.equal(box.boxLeft, 0, `words flush left: ${JSON.stringify(box)}`);
      }
      for (const box of boxes.slice(2)) {
        assert.deepEqual([box.width, box.height], [0, 0], `${box.label}: no room taken`);
        // Without a portrait the box keeps its layout: the name above the words, both flush left.
        assert.ok(box.wordsBelow >= 0 && box.wordsLeft === 0, `${box.label}: layout unchanged ${JSON.stringify(box)}`);
      }
      // The markup around the slot is unchanged: label and words still follow it.
      assert.ok(boxes.every((box) => box.outside === 3));
      // A portrait adds no text: the box reads exactly as before, so nothing about it can be copied out of it.
      for (const box of boxes) assert.equal(box.text, `${box.label}Words.`);
      const calls = await page.evaluate(() => window.portraitCalls);
      assert.deepEqual(calls.images, { 'srd-starter-wizard': 1 }, 'the speech boxes reuse the image already here');
      assert.deepEqual(errors, []);
      await page.close();
    }),
);
