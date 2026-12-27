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

// The Story while the GM works: narration, replies whose speaker has a portrait, and the activity line last.
// A poll redraws Story from fresh markup; while the GM works the activity line's time changes every second.
// Installed as window.storyRedraw: `cards` maps a card's key to its response blocks, in story order.
const installStory = (page) =>
  page.evaluate(() => {
    const { renderResponseBlocks } = window.SylviaPlayLoop;
    const { updateChronology, followStoryLatest } = window.SylviaSessionView;
    const story = document.getElementById('chronology');
    const card = (key, blocks) =>
      `<div class="story-card talk" data-chronology-key="${key}">${renderResponseBlocks(blocks, '')}</div>`;
    const activity = (seconds) =>
      '<details class="agent-activity" data-activity-phase="working" data-chronology-key="activity-turn" ' +
      'data-disclosure-key="activity-turn"><summary>GM activity' +
      '<span data-activity-status role="status" aria-live="polite" aria-atomic="true" ' +
      'class="agent-activity-status">Working</span>' +
      `<span class="activity-time" data-activity-time data-activity-started="1">${seconds}s</span></summary>` +
      '<span class="activity-actor">GM activity</span><div class="agent-activity-trail">' +
      '<p class="activity-observation" data-activity-observation>Working</p></div></details>';
    const words = 'The road bends past the old mill, and the river runs loud with the spring melt. '.repeat(4);
    const cards = {};
    for (let index = 0; index < 8; index += 1) cards[`narration-${index}`] = [{ kind: 'narration', text: words }];
    for (let index = 0; index < 3; index += 1) {
      cards[`reply-${index}`] = [
        { kind: 'narration', text: words },
        { kind: 'npc_dialogue', speaker_label: 'Lite caster', text: `Words ${index}.` },
      ];
    }
    window.storyRedraw = {
      story,
      cards,
      draw: (seconds) =>
        updateChronology(
          story,
          Object.entries(cards)
            .map(([key, blocks]) => card(key, blocks))
            .join('') + activity(seconds),
          () => {},
        ),
      follow: () => followStoryLatest(story),
      frame: () => new Promise((resolve) => requestAnimationFrame(() => resolve())),
      gap: () => Math.round(story.scrollHeight - story.clientHeight - story.scrollTop),
      // The Story cards whose children a redraw took out, apart from the activity line, which keeps itself current.
      watch() {
        const removed = [];
        const note = (records) => {
          for (const record of records) {
            if (!record.removedNodes.length || record.target.closest('.agent-activity')) continue;
            removed.push(record.target.closest('[data-chronology-key]')?.dataset.chronologyKey || record.target.id);
          }
        };
        const observer = new MutationObserver(note);
        observer.observe(story, { childList: true, subtree: true });
        return () => {
          note(observer.takeRecords());
          observer.disconnect();
          return removed;
        };
      },
    };
  });

// Draw the Story at the GM's third second and follow it, once its three portraits are drawn.
async function drawStory(page) {
  await installStory(page);
  await page.evaluate(() => {
    window.storyRedraw.draw(3);
    window.storyRedraw.follow();
  });
  await page.waitForFunction(() => document.querySelectorAll('#chronology .speaker-portrait img').length === 3, null, {
    timeout: 10000,
  });
  await settled(page);
}

test(
  'Story redraws while the GM works keep every speaker portrait and keep a following reader at the bottom',
  { timeout: TEST_TIMEOUT_MS },
  () =>
    withBrowser(async (browser) => {
      const { page, errors } = await open(browser);
      await show(page, srd, ART, IMAGES);
      await settled(page);
      await drawStory(page);
      const seen = await page.evaluate(async () => {
        const { story, draw, frame, gap, watch } = window.storyRedraw;
        await frame();
        const images = Array.from(story.querySelectorAll('.speaker-portrait img'));
        const start = { top: story.scrollTop, gap: gap() };
        const stop = watch();
        const frames = [];
        // Five polls a second apart: only the activity line's time differs. Where the view is once the redraw's
        // task is done (the portrait filler included), before the browser's scroll event can put it back, and in
        // the next frame: a frame can be painted between the two.
        for (let seconds = 4; seconds <= 8; seconds += 1) {
          draw(seconds);
          await Promise.resolve();
          frames.push({ poll: seconds - 3, when: 'after the redraw', top: story.scrollTop, gap: gap() });
          await frame();
          frames.push({ poll: seconds - 3, when: 'next frame', top: story.scrollTop, gap: gap() });
        }
        return {
          scrollable: story.scrollHeight - story.clientHeight > 300,
          start,
          frames,
          removed: stop(),
          sameImages:
            images.every((img) => img.isConnected) &&
            story.querySelectorAll('.speaker-portrait img').length === images.length,
          time: story.querySelector('[data-activity-time]').textContent,
        };
      });
      assert.ok(seen.scrollable, 'the Story scrolls');
      assert.ok(Math.abs(seen.start.gap) <= 1, `the reader starts at the bottom: ${JSON.stringify(seen.start)}`);
      // After each poll the reader is still at the bottom: the view never jumps up, not even until the next frame.
      for (const at of seen.frames) {
        assert.ok(Math.abs(at.gap) <= 1, `poll ${at.poll}, ${at.when}: at the bottom, not ${at.gap}px above it`);
        assert.ok(
          at.top >= seen.start.top - 1,
          `poll ${at.poll}, ${at.when}: the view moved up from ${seen.start.top} to ${at.top}`,
        );
      }
      // The activity line counts on; no reply is drawn again, so no portrait comes off and goes back on.
      assert.equal(seen.time, '8s');
      assert.deepEqual(seen.removed, [], 'no Story card had its contents replaced');
      assert.ok(seen.sameImages, 'every portrait is the image drawn before the polls');
      assert.deepEqual(errors, []);
      await page.close();
    }),
);

test(
  'a reply whose own words change is drawn again with its portrait, and a portrait that arrives later fills its card',
  { timeout: TEST_TIMEOUT_MS },
  () =>
    withBrowser(async (browser) => {
      const { page, errors } = await open(browser);
      // The Captain's art is asked for only when a speech box needs it, and arrives when the test says.
      const art = {
        ...ART,
        speakers: { ...ART.speakers, Captain: 'story-captain' },
        art: { ...ART.art, 'story-captain': {} },
      };
      await show(page, srd, art, { ...IMAGES, 'story-captain': PIXEL });
      await settled(page);
      await page.evaluate(() => {
        const bridge = window.portraitsQA.state.bridge;
        const image = bridge.portrait_image;
        const arrival = new Promise((resolve) => {
          window.captainArrives = resolve;
        });
        bridge.portrait_image = async (artId) => {
          if (artId === 'story-captain') await arrival;
          return image(artId);
        };
      });
      await drawStory(page);
      const changed = await page.evaluate(async () => {
        const { story, cards, draw, frame } = window.storyRedraw;
        const reply = story.querySelector('[data-chronology-key="reply-1"]');
        const before = reply.querySelector('.speaker-portrait img');
        const others = ['reply-0', 'reply-2'].map((key) =>
          story.querySelector(`[data-chronology-key="${key}"] .speaker-portrait img`),
        );
        cards['reply-1'] = [
          cards['reply-1'][0],
          { kind: 'npc_dialogue', speaker_label: 'Lite caster', text: 'New words.' },
        ];
        draw(4);
        await frame();
        return {
          sameCard: story.querySelector('[data-chronology-key="reply-1"]') === reply,
          words: reply.querySelector('.npc-dialogue .story-text')?.textContent,
          oldImageGone: !before.isConnected,
          othersKept: others.every((img) => img.isConnected),
        };
      });
      assert.deepEqual(changed, { sameCard: true, words: 'New words.', oldImageGone: true, othersKept: true });
      await page.waitForFunction(
        () => document.querySelector('[data-chronology-key="reply-1"] .speaker-portrait img')?.complete,
        null,
        { timeout: 10000 },
      );
      // A new reply from a speaker whose portrait hasn't arrived: its box is drawn without one, and polls that
      // change only the time leave it as drawn until the portrait arrives and fills it in place.
      const waiting = await page.evaluate(async () => {
        const { story, cards, draw, frame, watch } = window.storyRedraw;
        cards['reply-captain'] = [{ kind: 'npc_dialogue', speaker_label: 'Captain', text: 'Hold the line.' }];
        draw(5);
        const box = story.querySelector('[data-chronology-key="reply-captain"]');
        const stop = watch();
        draw(6);
        await frame();
        draw(7);
        await frame();
        const empty = !box.querySelector('.speaker-portrait img');
        window.captainArrives();
        return { empty, removed: stop() };
      });
      assert.deepEqual(waiting, { empty: true, removed: [] });
      await page.waitForFunction(
        () => document.querySelector('[data-chronology-key="reply-captain"] .speaker-portrait img')?.complete,
        null,
        { timeout: 10000 },
      );
      const filled = await page.evaluate(async () => {
        const { story, draw, frame, watch } = window.storyRedraw;
        const img = story.querySelector('[data-chronology-key="reply-captain"] .speaker-portrait img');
        const stop = watch();
        draw(8);
        await frame();
        draw(9);
        await frame();
        return {
          kept: img.isConnected,
          art: img.closest('.actor-portrait').dataset.art,
          removed: stop(),
        };
      });
      assert.deepEqual(filled, { kept: true, art: 'story-captain', removed: [] });
      assert.deepEqual(errors, []);
      await page.close();
    }),
);

test(
  'somebody met during play has their portrait beside their first words, with one more question to the owner',
  { timeout: TEST_TIMEOUT_MS },
  () =>
    withBrowser(async (browser) => {
      const { page, errors } = await open(browser);
      await show(page, srd, ART, { ...IMAGES, 'story-ferry': PIXEL });
      await settled(page);
      await installStory(page);
      const cast = () => page.evaluate(() => window.portraitCalls.cast);
      assert.equal(await cast(), 1);
      // A new reply: the ferry keeper came on record with it, and no panel shows them. So did somebody without art.
      await page.evaluate(
        (art) => {
          const bridge = window.portraitsQA.state.bridge;
          bridge.campaign_portraits = async (campaignId) => {
            window.portraitCalls.cast += 1;
            return { campaign_id: campaignId, ...art };
          };
          const { cards, draw } = window.storyRedraw;
          const says = (id, name) => ({ kind: 'npc_dialogue', speaker_id: id, speaker_label: name, text: 'We are.' });
          cards['reply-ferry'] = [says('keeper', 'Ferry keeper'), says('watch', 'Night watch')];
          draw(4);
        },
        {
          ...ART,
          actors: { ...ART.actors, keeper: 'story-ferry' },
          art: { ...ART.art, 'story-ferry': {} },
        },
      );
      const box = (id) => `#chronology .speaker-portrait[data-speaker-id="${id}"]`;
      await page.locator(`${box('keeper')} > .actor-portrait[data-art="story-ferry"] > img`).waitFor();
      assert.equal(await page.locator(`${box('watch')} img`).count(), 0);
      assert.equal(await cast(), 2);
      // Redraws, and more words from both, ask nothing again.
      await page.evaluate(async () => {
        const { cards, draw, frame } = window.storyRedraw;
        for (let second = 5; second < 9; second += 1) {
          cards[`more-${second}`] = cards['reply-ferry'].map((block) => ({ ...block, text: `Words ${second}.` }));
          draw(second);
          await frame();
        }
      });
      await settled(page);
      assert.equal(await page.locator(`${box('keeper')} img`).count(), 5);
      assert.equal(await cast(), 2);
      assert.deepEqual(errors, []);
      await page.close();
    }),
);
