// The line that offers an adventure to a new player is the player's, not the Game Master's. A campaign
// is played on a marked adventure to its ending, shortened with /compact and continued with a second
// marked adventure, and every request its model gets is kept: Home shows the line, no request has it.
// Real rendered Home, the Rust host and owner, and a stand-in model.
//
// The browser session crates/sylvia-compare/browser/starter-line-stays-with-the-player.session.json runs it.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const http = require('node:http');
const path = require('node:path');
const { chromium } = require('playwright');

const origin = process.env.SYLVIA_TEST_WEBUI_ORIGIN;
const standin = process.env.SYLVIA_TEST_STANDIN_URL;
const library = path.join(process.env.SYLVIA_TEST_DATA, 'campaign-plans');
const made = path.join(
  __dirname,
  '../crates/sylvia-app/tests/vectors/no_ruleset_saved_plan/library',
  'campaign-plan-reusable-84ecf99cbe67bc3289438bd7-4055c22686d88f64',
);
const FIRST = 'Carry one small lamp up a dark tower before the tide turns.';
const SECOND = 'Find who rings the harbour bell when nobody is awake.';

const sha256 = (/** @type {string} */ text) => crypto.createHash('sha256').update(text, 'utf8').digest('hex');
/** The saved form of a record: its names in order, with no spaces. @returns {string} */
const canonical = (/** @type {any} */ value) => {
  if (Array.isArray(value)) return `[${value.map(canonical).join(',')}]`;
  if (!value || typeof value !== 'object') return JSON.stringify(value);
  const fields = Object.keys(value).sort();
  return `{${fields.map((name) => `${JSON.stringify(name)}:${canonical(value[name])}`).join(',')}}`;
};

/** Put a made-up No Ruleset adventure with the line in the player's library, and give its id. */
function marked(/** @type {string} */ pitch, /** @type {Record<string, unknown>} */ changes) {
  const plan = { ...JSON.parse(fs.readFileSync(path.join(made, 'plan.json'), 'utf8')), ...changes };
  plan.starter = { pitch };
  // The party can go on after this ending, so another adventure can follow it.
  plan.ending.outcomes[0].open_world = true;
  const markdown = fs.readFileSync(path.join(made, 'plan.md'), 'utf8').replace('Harbour Lights', plan.title);
  const content = sha256(canonical(plan) + markdown);
  const id = `campaign-plan-reusable-${sha256(plan.title).slice(0, 24)}-${content.slice(0, 16)}`;
  const folder = path.join(library, id);
  fs.mkdirSync(folder, { recursive: true });
  fs.writeFileSync(path.join(folder, 'plan.json'), canonical(plan));
  fs.writeFileSync(path.join(folder, 'plan.md'), markdown);
  const record = {
    artifact_id: id,
    content_sha256: content,
    format_id: 'sylvia-gm-reusable-campaign-plan',
    format_version: 2,
    plan_content_sha256: sha256(canonical(plan)),
    setup_id: null,
    source_plan_content_sha256: sha256(canonical(plan)),
    summary: plan.premise,
    title: plan.title,
  };
  fs.writeFileSync(path.join(folder, 'record.json'), canonical(record));
  return id;
}

/** The stand-in model behind a door that keeps every request made to it. */
async function keptModel() {
  /** @type {string[]} */ const requests = [];
  const server = http.createServer(async (request, response) => {
    const chunks = [];
    for await (const chunk of request) chunks.push(chunk);
    const body = Buffer.concat(chunks).toString('utf8');
    if (request.method === 'POST') requests.push(body);
    const { host: _host, 'content-length': _length, ...headers } = request.headers;
    const answer = await fetch(`${standin}${request.url}`, {
      method: request.method,
      headers: /** @type {Record<string, string>} */ (headers),
      ...(body ? { body } : {}),
    });
    response.writeHead(answer.status, { 'content-type': answer.headers.get('content-type') || '' });
    response.end(Buffer.from(await answer.arrayBuffer()));
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', () => resolve(undefined)));
  const { port } = /** @type {import('node:net').AddressInfo} */ (server.address());
  const url = `http://127.0.0.1:${port}${new URL(standin).pathname.replace(/\/$/, '')}`;
  return { url, requests, close: () => server.close() };
}

test('a new player reads the line on Home, and no model request ever has it', async () => {
  const first = marked(FIRST, {});
  const second = marked(SECOND, { id: 'harbour-bell', title: 'The Harbour Bell', premise: 'The bell rings at night.' });
  const model = await keptModel();
  const browser = await chromium.launch();
  try {
    const page = await browser.newPage();
    await page.goto(`${origin}/app.html`);
    const lines = page.locator('#home-starters .home-starter-copy');
    await lines.nth(1).waitFor();
    const shown = (await lines.allInnerTexts()).join('\n');
    assert.ok(shown.includes(FIRST) && shown.includes(SECOND), shown);

    let sent = 0;
    /** One owner command, as the page sends it. @returns {Promise<any>} */
    const command = async (/** @type {string} */ method, /** @type {object} */ params = {}) => {
      sent += 1;
      const reply = await page.evaluate(
        async (body) => {
          const response = await fetch('/api/command', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json', 'X-Sylvia-WebUI': '1' },
            body: JSON.stringify(body),
          });
          return response.json();
        },
        { id: `line-${sent}`, method, params },
      );
      assert.equal(reply.ok, true, `${method}: ${JSON.stringify(reply).slice(0, 900)}`);
      return reply.result;
    };
    await command('save_provider_settings', {
      provider_id: 'player-model',
      preset_id: 'custom',
      display_name: 'A model',
      base_url: model.url,
      credential: process.env.SYLVIA_TEST_STANDIN_KEY,
      model_id: process.env.SYLVIA_TEST_STANDIN_MODEL,
      model_name: 'A model',
      context_window: 4000000,
      configured_context_window: 1000000,
      max_output_tokens: 4096,
      transport: 'chat_completions',
    });
    const [{ provider_id, model_id }] = await command('model_choices');
    const name = 'Harbour Lights';
    const draft = await command('create_guided_campaign_draft', {
      operation_id: 'line-draft',
      display_name: name,
      provider_id,
      model_id,
    });
    const { campaign_id, builder_session_id } = draft;
    /** @type {[string, object][]} */
    const answers = [
      ['ruleset', { candidate_id: null, setup: 'structured' }],
      ['plan', { plan_id: null, plan_mode: 'saved', saved_plan_id: first }],
      ['name', { display_name: name }],
      [
        'participants',
        {
          player_character_id: null,
          player_character: { name: 'Mara Venn', description: 'She never leaves a light untended.' },
          companion_ids: [],
        },
      ],
      ['boundaries_preferences', { boundaries: '', preferences: 'Mystery' }],
      ['specific_requests', { no_additional_requests: true, requests: '' }],
    ];
    for (const [revision, [step, answer]] of answers.entries()) {
      await command('advance_guided_campaign_draft', {
        operation_id: `line-${step}`,
        campaign_id,
        builder_session_id,
        expected_construction_revision: revision,
        current_step: step,
        visible_answer: step,
        answer,
      });
    }
    await command('start_guided_campaign', {
      operation_id: 'line-start',
      campaign_id,
      builder_session_id,
      display_name: name,
      candidate_id: null,
      setting_id: null,
      plan_id: null,
      player_character_id: null,
      companion_ids: [],
      premise: 'Preferences: Mystery',
    });
    const ready = await command('finalize_campaign_construction', {
      campaign_id,
      dm_provider_id: provider_id,
      dm_model_id: model_id,
    });
    const session_id = ready.handoff.dm_session_id;

    /** What the model was sent while `work` ran. */
    const during = async (/** @type {() => Promise<unknown>} */ work) => {
      const before = model.requests.length;
      await work();
      const requests = model.requests.slice(before);
      assert.ok(requests.length, 'the model was asked');
      return requests.join('\n');
    };
    let turns = 0;
    /** The player writes, and the Game Master makes `calls`. */
    const says = (/** @type {string} */ words, /** @type {[string, object][]} */ ...calls) => {
      turns += 1;
      const text = [words, ...calls.map(([tool, input]) => `[call:${tool} ${JSON.stringify(input)}]`)].join(' ');
      return during(async () => {
        const campaigns = await command('campaign_index');
        await command('submit_session_input', {
          session_id,
          turn_id: campaigns.find((/** @type {any} */ item) => item.campaign_id === campaign_id).turn_id,
          attempt_id: `line-attempt-${turns}`,
          message_id: `line-message-${turns}`,
          user_text: text,
          ooc_text: null,
          allow_public_web: false,
          builder_start: false,
          player_action_id: null,
          automatic_response: false,
          redirect_interruption_id: null,
          campaign_ending_choice: null,
        });
      });
    };
    /** @returns {[string, object]} */
    const read = (/** @type {string} */ place) => ['read_campaign_reference', { source: 'campaign_plan', path: place }];

    const opening = await during(() =>
      command('start_dm_session', { campaign_id, session_id, turn_id: ready.dm_turn_id }),
    );
    assert.match(opening, /Quiet, salt-worn mystery/, 'the opening request has the adventure');

    const reads = await says(
      'I look up at the tower.',
      read('structured'),
      read('readable'),
      read('adventures'),
      read('adventures/1/structured'),
      read('adventures/1/markdown'),
      ['search_campaign_knowledge', { query: 'small lamp dark tower tide' }],
    );
    assert.match(reads, /package_closure_sha256/, 'the whole Plan was read');
    assert.match(reads, /someone knows more than they say/, 'its text was read');

    await says('I light the lamp again.', [
      'update_campaign_file',
      {
        state_change: 'changed',
        state_change_summary: 'The lamp is lit.',
        plan_progress: ['relight', 'act-1', 'ending:light-restored'].map((plan_item_id) => ({
          plan_item_id,
          progress_status: 'resolved',
          progress_summary: 'The lamp at Gull Point is lit again.',
        })),
        revised_player_facing_response: [{ kind: 'narration', text: 'The light burns again over the harbour.' }],
      },
    ]);
    const shortened = await says('/compact');
    assert.match(shortened, /I look up at the tower/, 'the summary is written from the story so far');

    const preview = await command('preview_campaign_sequel', { campaign_id, session_id, source_id: second });
    await command('append_campaign_sequel', {
      campaign_id,
      session_id,
      operation_id: 'line-sequel',
      source_id: second,
      expected_revision: preview.basis.expected_revision,
      preview_sha256: preview.preview_sha256,
      review: { connection: 'Mara hears the bell the next night.', timeline: 'after', reviewed: true },
    });
    const continued = await says(
      'I listen for the bell.',
      read('structured'),
      read('readable'),
      read('adventures'),
      read('adventures/1/structured'),
      read('adventures/2/structured'),
    );
    assert.match(continued, /Mara hears the bell the next night/, 'the next request has the new adventure');
    assert.match(continued, /The Harbour Bell/);

    for (const [index, request] of model.requests.entries()) {
      for (const line of [FIRST, SECOND]) {
        const at = request.indexOf(line);
        assert.equal(at, -1, `request ${index + 1}: ${request.slice(Math.max(0, at - 300), at + 80)}`);
      }
    }
    console.log(`${model.requests.length} model requests, none with the line`);
  } finally {
    await browser.close();
    model.close();
  }
});
