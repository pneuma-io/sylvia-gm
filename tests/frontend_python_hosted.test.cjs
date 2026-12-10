// Frontend behaviour, safety and product-decision checks that Python's suite used to host
// (`tests/test_alpha_f6c_canonical_frontend.py`, `tests/test_gcs_message_presentation.py`,
// `tests/test_sylvia_gm_identity.py`), ported for the Rust owner so they keep running once the
// Python suite is retired (lane 1 test audit, `docs/rust-port/test-audit/lane-1.md`, gap T).
// Each test keeps its Python name and assertions. Wording-only pins stay out (the audit's policy:
// text pins are not ported unless they guard a safety property or a product decision).
const { test } = require('node:test');
const assert = require('node:assert/strict');
const childProcess = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');

const repository = path.join(__dirname, '..');
const frontendDir = path.join(repository, 'src-tauri', 'frontend');
const read = (name) => fs.readFileSync(path.join(frontendDir, name), 'utf8');
const { appParts, appText, hasCode, hostSource, locate } = require('./frontend_sources.cjs');
const rust = hostSource();

// Python's `_renderer_runtime_text`: the source with explanatory comments removed.
function runtimeText(name) {
  const content = read(name);
  if (name.endsWith('.html')) return content.replace(/<!--[\s\S]*?-->/g, '');
  return content.replace(/\/\*[\s\S]*?\*\//g, '').replace(/^[ \t]*\/\/.*$/gm, '');
}

// The page script, its parts in load order, as runtime text.
const pageRuntimeText = () => appParts().map(runtimeText).join('\n');

// Python's `text.split(start, 1)[1].split(end, 1)[0]`.
function section(text, start, end) {
  const from = locate(text, start);
  assert.ok(from, `missing section start: ${start}`);
  const rest = text.slice(from.at + from.length);
  if (end === undefined) return rest;
  const stop = locate(rest, end);
  return stop ? rest.slice(0, stop.at) : rest;
}

function before(text, first, second) {
  const a = locate(text, first);
  const b = locate(text, second);
  assert.ok(a, `missing: ${first}`);
  assert.ok(b, `missing: ${second}`);
  assert.ok(a.at < b.at, `${first} must come before ${second}`);
}

// The renderer as Python's checks load it: `window.SylviaGMFrontend` from the page script in Node.
global.window = global.window || {};
global.document = global.document || { addEventListener() {} };
for (const part of appParts()) require(path.join(frontendDir, part));
const frontend = window.SylviaGMFrontend;
const appFiles = [...new Set([...fs.readdirSync(frontendDir).filter((name) => /^app\./.test(name)), ...appParts()])];

// ---- safety ----

test('secret patterns are absent from frontend files', () => {
  const patterns = ['bearer ', 'authorization:', 'secret_hex', 'expected_response_hex', 'database', '.db', 'sqlite',
    '8700', '8701', '8702'];
  assert.ok(appFiles.length >= 3, `expected app.html, app.css, app.js; got ${appFiles}`);
  for (const name of appFiles) {
    // An operation display label is not an owner database address.
    const content = runtimeText(name).toLowerCase().replaceAll("'write to database'", "'save campaign state'");
    for (const pattern of patterns) assert.ok(!content.includes(pattern), `secret pattern '${pattern}' in ${name}`);
  }
});

test('the renderer loads no remote content', () => {
  const visibleTextUrls = [
    "status.textContent = 'Could not open your browser. Visit https://code.claude.com/docs/en/legal-and-compliance';",
  ];
  for (const statement of visibleTextUrls) {
    assert.equal(appText().split(statement).length - 1, 1, 'reviewed visible-text URL changed in the page script');
  }
  for (const name of appFiles) {
    let content = read(name);
    if (appParts().includes(name)) for (const statement of visibleTextUrls) content = content.replace(statement, '');
    content = content.toLowerCase();
    for (const scheme of ['http://', 'https://', 'ws://', 'wss://']) {
      assert.ok(!content.includes(scheme), `unreviewed remote address in ${name}`);
    }
    for (const loader of ['xmlhttprequest', 'websocket', 'eventsource', 'sendbeacon']) {
      assert.ok(!content.includes(loader), `network API ${loader} in ${name}`);
    }
    assert.ok(!/\bfetch\s*\(|\bimport\s*[("'`{*]/.test(content), name);
    assert.ok(!/(?:src|href|action|srcset)\s*=\s*["'`]?\s*\/\/|url\(\s*["']?\s*\/\//.test(content),
      `protocol-relative remote address in ${name}`);
  }
});

test('controls do not depend on inline handlers', () => {
  assert.equal(/\bon[a-z]+\s*=/i.test(read('app.html')), false);
  assert.equal(/<[a-z][^>]*\s+on[a-z]+\s*=/i.test(pageRuntimeText()), false);
});

test('provider settings are owner controlled and never persisted in browser storage', () => {
  const html = read('app.html');
  const js = pageRuntimeText();
  for (const control of ['provider-endpoint', 'provider-credential', 'provider-model-id', 'discover-provider-models-btn',
    'save-provider-btn', 'configured-provider-list']) {
    assert.ok(html.includes(`id="${control}"`), control);
  }
  for (const command of ['provider_settings', 'discover_provider_models', 'save_provider_settings',
    'remove_provider_settings']) {
    assert.ok(js.includes(`'${command}'`), command);
    assert.ok(rust.includes(command), command);
  }
  assert.ok(js.includes('provider.credential_error'));
  assert.ok(js.includes('providerSettings'));
  assert.ok(js.includes('Remove this connection and its saved API key?'));
  assert.ok(js.includes("localStorage.setItem('sylvia-gm-theme'"));
  assert.ok(!js.includes("localStorage.setItem('provider"));
  assert.ok(js.includes('No configured models'));
  const create = section(js, 'async function createNoRulesCampaign()', 'async function exportSelectedCampaign()');
  assert.ok(!create.includes('preview.synthetic'));
});

test('talk markdown preserves structure and rejects unsafe markup', () => {
  const rendered = frontend.renderNarrationMarkdown(
    '# Arrival\n\nThe **door** opens.\nSecond line.\n\n- One\n- Two\n\n<script>alert(1)</script>\n\n[bad](javascript:alert(1))');
  assert.ok(rendered.includes('<h1>Arrival</h1>'));
  assert.ok(rendered.includes('<p>The <strong>door</strong> opens.<br>Second line.</p>'));
  assert.ok(rendered.includes('<ul><li>One</li><li>Two</li></ul>'));
  assert.ok(rendered.includes('&lt;script&gt;alert(1)&lt;/script&gt;'));
  assert.ok(!rendered.includes('<script>'));
  assert.ok(!rendered.includes('href="javascript:'));
});

test('talk markdown renders pipe tables and keeps cells safe', () => {
  const rendered = frontend.renderNarrationMarkdown(
    '| Ability | Base | Adjustment | Final | Modifier |\n'
    + '| :--- | ---: | --- | ---: | ---: |\n'
    + '| Strength | 10 | +2 | **12** | +1 |\n'
    + '| Notes | two \\| choices | [safe](https://example.com) | <script>alert(1)</script> | [bad](javascript:alert(1)) |\n\n'
    + 'Name | Detail\n--- | ---\nFeature | `one|two`');
  assert.ok(rendered.startsWith('<div class="markdown-table-wrap"><table>'));
  assert.ok(rendered.includes('<thead><tr><th scope="col">Ability</th><th scope="col">Base</th>'));
  assert.ok(rendered.includes('<td>Strength</td><td>10</td><td>+2</td><td><strong>12</strong></td>'));
  assert.ok(rendered.includes('<td>Notes</td><td>two | choices</td>'));
  assert.ok(rendered.includes('href="https://example.com"'));
  assert.ok(rendered.includes('&lt;script&gt;alert(1)&lt;/script&gt;'));
  assert.ok(!rendered.includes('<script>'));
  assert.ok(!rendered.includes('href="javascript:'));
  assert.ok(rendered.includes('<th scope="col">Name</th><th scope="col">Detail</th>'));
  assert.ok(rendered.includes('<td>Feature</td><td><code>one|two</code></td>'));
  const tableStyles = section(read('app.css'), '.markdown-table-wrap', '.story-card.think');
  assert.ok(tableStyles.includes('overflow-x: auto'));
});

const checkPayload = (skill, target, context, extra = {}) => ({
  tool_name: 'd20_test', parameters: { skill, target_number: target, ...extra }, result: { context },
});

test('skill check cards handle mismatch, missing rolls and untrusted text', () => {
  const [mismatch, automatic, escaped] = [
    checkPayload('stealth', null, {
      _adjusted_total: 25, _outcome: 'success', _modifier: 99, _guidance_bonus: 3, _lasting_d20_modifier: 0,
      _exhaustion_penalty: 1, _effective_disadvantage: true, _d20_test: { results: [18, 7], total: 7, modifier: 2 },
    }, { actor: 'rift-private-identifier' }),
    checkPayload('perception', null, {
      _outcome: 'failure', _automatic_failure_reason: 'cannot_see', _d20_test: { results: [], total: null },
    }),
    checkPayload('<img src=x onerror=alert(1)>', 10, {
      _adjusted_total: 10, _outcome: 'success', _modifier: 0, _d20_test: { results: [10], total: 10, modifier: 0 },
      actor: { data: { name: '<script>bad()</script>' } },
    }),
  ].map((payload) => frontend.toolResultMarkup(payload, ''));
  assert.ok(mismatch.includes('D20 results</span><span class="result-card-value">18, 7</span>'));
  assert.ok(mismatch.includes('Roll mode</span><span class="result-card-value">Disadvantage</span>'));
  assert.ok(mismatch.includes('Total</span><span class="result-card-value">25</span>'));
  assert.ok(!mismatch.includes('= 25'));
  assert.ok(mismatch.includes('Modifier</span><span class="result-card-value">2</span>'));
  assert.ok(!mismatch.includes('99'));
  assert.ok(!mismatch.includes('DC 0'));
  assert.ok(!mismatch.includes('rift-private-identifier'));
  assert.ok(automatic.includes('Automatic failure'));
  assert.ok(!automatic.includes('Roll 0'));
  assert.ok(!automatic.includes('Total</span><strong>0</strong>'));
  assert.ok(escaped.includes('&lt;script&gt;bad()&lt;/script&gt;'));
  assert.ok(escaped.includes('&lt;Img Src=X Onerror=Alert(1)&gt; check'));
  assert.ok(!escaped.includes('<script>'));
});

test('ruleset result cards use the safe projected operation details', () => {
  const js = pageRuntimeText();
  const dmRender = section(js, 'async function renderDMSession(campaignId,', 'async function renderPlayerProjection');
  const presentation = section(js, 'function toolPresentation(content)', 'function renderProjection');
  assert.ok(dmRender.includes('...projectedPayload'));
  assert.ok(presentation.includes('recordedCheckPresentation'));
  assert.ok(!presentation.includes('skillCheckCardMarkup'));
  assert.ok(!presentation.includes('Completed and saved'));
  const fallback = presentation.split('function finiteProjectedNumber')[0];
  assert.ok(/return null;\s*}\s*$/.test(fallback));
});

test('the GM tool loop is grouped into one spoiler-safe activity card', () => {
  const js = pageRuntimeText();
  const dmRender = section(js, 'async function renderDMSession(campaignId,', 'async function renderPlayerProjection');
  for (const text of ["content.kind === 'gm_turn_activity'", 'Starting scene prepared', 'Turn resolved',
    'Private GM notes remain hidden', 'Ruleset outcomes appear separately']) {
    assert.ok(js.includes(text), text);
  }
  for (const text of ["content.kind === 'gm_system_contract'", "content.kind === 'ready_to_begin_reference'",
    "startsWith('provider_')"]) {
    assert.ok(dmRender.includes(text), text);
  }
});

// `test_gcs_message_presentation.test_response_blocks_keep_order_safe_text_and_legacy_fallback`.
test('response blocks keep order, safe text and the legacy fallback', () => {
  const blocks = [
    { kind: 'narration', text: 'The door opens.' },
    { kind: 'npc_dialogue', speaker_label: 'Chloe', text: 'Come in.' },
    { kind: 'npc_dialogue', speaker_label: '<hidden>', text: '<script>bad()</script>' },
    { kind: 'ooc', text: 'Saved your preference.' },
  ];
  const html = frontend.renderResponseBlocks(blocks, '');
  const legacy = frontend.renderResponseBlocks(null, 'Old prose');
  before(html, 'The door opens', 'Chloe');
  before(html, 'Chloe', '&lt;hidden&gt;');
  before(html, '&lt;hidden&gt;', 'OOC · Sylvia');
  assert.ok(!html.includes('<script>'));
  assert.equal(html.split('aria-label="NPC dialogue"').length - 1, 2);
  assert.ok(legacy.includes('Old prose'));
});

// ---- product decisions ----

test('no D&D or TTRPG assumptions in the frontend', () => {
  const patterns = ['d&d', 'dnd', 'ttrpg', 'cairn', 'srd', 'initiative', 'hit points', 'hp bar', 'armor class',
    'spell slot', 'saving throw', 'ability check'];
  for (const name of appFiles) {
    const content = runtimeText(name).toLowerCase()
      // The compatibility label is presentation, never a rules resolver.
      .replace("return packageid === 'sylvia.srd-lite.bg3' ? 'srd lite' : label || packageid;", '')
      // Selected package data may name a saving throw.
      .replaceAll("'saving throw'", "''").replaceAll('`saving throws:', '`proficiencies:');
    for (const pattern of patterns) assert.ok(!content.includes(pattern), `'${pattern}' in ${name}`);
  }
});

test('the renderer generates no client-side truth', () => {
  const js = appText();
  for (const text of ['Math.random', 'expected_revision: 0', "package_id: ''", "tool_name: ''", 'owner-local']) {
    assert.ok(!js.includes(text), text);
  }
});

test('the renderer never retries automatically', () => {
  const js = pageRuntimeText();
  assert.ok(js.includes('retry'));
  assert.equal(/set(?:timeout|interval)\s*\(\s*(?:\(\)\s*=>\s*)?retry\b/i.test(js), false);
});

test('a new campaign remains available without a configured model', () => {
  const js = pageRuntimeText();
  const refresh = section(js, 'async function refreshModelChoices()', 'function chatModelModeLabel()');
  assert.ok(refresh.includes('deterministicCampaignButtons'));
  assert.ok(refresh.includes("$('home-new-campaign-btn')"));
  before(refresh, 'deterministicCampaignButtons.forEach((button) => { button.disabled = false; });',
    'if (!state.modelChoices.length)');
  assert.ok(refresh.includes('modelRequiredCreationButtons.forEach'));
});

test('the model guidance warning and badge stay removed (#258)', () => {
  assert.ok(!read('app.css').includes('.model-guidance-'));
});

// `test_sylvia_gm_identity`: the retired identity is gone and Sylvia has no Pneuma co-brand.
test('current product surfaces reject the retired identity', () => {
  const retired = 'retired-checkout-fixture';
  const listed = (args) => childProcess.execFileSync('git', ['ls-files', '-z', ...args], { cwd: repository })
    .toString('utf8').split('\0').filter(Boolean);
  const violations = [];
  for (const relative of [...new Set([...listed([]), ...listed(['--others', '--exclude-standard'])])].sort()) {
    if (relative === 'tests/test_sylvia_gm_identity.py' || relative === 'tests/frontend_python_hosted.test.cjs') continue;
    const normalized = relative.replaceAll('\\', '/');
    if (normalized.toLowerCase().includes(retired)) {
      violations.push(`retired path: ${normalized}`);
      continue;
    }
    const full = path.join(repository, relative);
    if (fs.existsSync(full) && fs.statSync(full).isFile() && fs.readFileSync(full).toString('latin1').toLowerCase().includes(retired)) {
      violations.push(`retired content: ${normalized}`);
    }
  }
  assert.deepEqual(violations, []);
});

test('the frontend presents Sylvia without a Pneuma co-brand', () => {
  const html = read('app.html');
  const js = appText();
  assert.ok(html.includes('Sylvia GM'));
  assert.ok(html.includes('src="assets/sylvia-portrait.png" alt=""'));
  assert.ok(html.includes('<span class="portrait-label">Sylvia</span>'));
  assert.ok(html.includes('<span class="portrait-sub">Game Master</span>'));
  assert.ok(!html.includes('Session Guide'));
  assert.ok(js.includes('SylviaGMFrontend'));
  assert.ok(js.includes('__sylviaGMBridge'));
  assert.ok(!html.includes('Pneuma IO'));
  assert.ok(!js.includes('Pneuma IO'));
});

// ---- behaviour ----

test('talk markdown does not treat pipe prose or fenced tables as tables', () => {
  assert.equal(
    frontend.renderNarrationMarkdown('Choose north | south when the road forks.\n\n```markdown\nName | Score\n--- | ---\nNessa | 12\n```'),
    '<p>Choose north | south when the road forks.</p><pre><code class="language-markdown">Name | Score\n--- | ---\nNessa | 12</code></pre>');
});

test('talk markdown normalizes common LaTeX arrows', () => {
  assert.equal(
    frontend.renderNarrationMarkdown(
      'Rift $\\rightarrow$ breach; \\rightarrow warning; $\\leftarrow$ retreat; \\leftarrow safety; '
      + '$\\leftrightarrow$ flux; \\leftrightarrow passage. A $5 toll, C:\\\\Rift\\\\notes, and \\ordinary text stay literal.'),
    '<p>Rift → breach; → warning; ← retreat; ← safety; ↔ flux; ↔ passage. '
    + 'A $5 toll, C:\\\\Rift\\\\notes, and \\ordinary text stay literal.</p>');
});

test('a campaign index failure is not rendered as an empty library', () => {
  const js = pageRuntimeText();
  const refresh = section(js, 'async function refreshCampaignIndex()', 'function panelLayout()');
  const rail = section(js, 'function renderHome()', 'function renderBuilderChatRail()');
  assert.ok(refresh.includes('campaignIndexStatus'));
  assert.ok(js.includes('campaignIndexRequestId: 0'));
  assert.ok(refresh.includes('const requestId = ++state.campaignIndexRequestId;'));
  assert.equal(refresh.split('if (requestId !== state.campaignIndexRequestId) return;').length - 1, 2);
  assert.ok(!section(refresh, 'catch (e)').includes('state.campaigns = []'));
  for (const text of ['Loading campaigns', 'Campaign list could not be loaded', 'Retry', 'No ongoing campaigns yet']) {
    assert.ok(rail.includes(text), text);
  }
});

test('the turn lifecycle keeps send locked until terminal or recovery', () => {
  const js = pageRuntimeText();
  const submit = section(js, 'async function submitInput(text,', 'function startProjectionPolling');
  const dmRender = section(js, 'async function renderDMSession(campaignId,', 'async function renderPlayerProjection');
  const retryCard = section(js, 'function retryCardContent(', 'function wireRetryCard(');
  assert.ok(js.includes('refreshSessionInputAdmission'));
  before(submit, 'activity = beginSessionActivity(activity, command.attempt_id);', 'refreshActivityControls(activity);');
  before(submit, 'refreshActivityControls(activity);', 'state.bridge.submit_session_input(command)');
  assert.ok(dmRender.includes('session_attempt_terminal'));
  assert.ok(dmRender.includes('safe_payload: { ...terminal, ...(projection.safe_payload || {}) }'));
  assert.ok(retryCard.includes('payload.saved_changes === true'));
  assert.ok(retryCard.includes('recovery_kind'));
  // An interrupted turn leaves the box open; sending then asks on the turn's card. While the GM
  // works or queued actions save, a plain message queues and goes when the turn ends (G22, G23).
  assert.ok(!js.includes('unresolvedDmTurn'));
  assert.ok(submit.includes('activity.heldSend = { text };'));
  before(submit, 'if (plainDmInput && (activityIsWorking(activity) || queueLane?.pending)) {', 'const command = {');
  assert.ok(submit.includes('releaseQueuedSend(sessionId);'));
  assert.ok(js.includes('if (!lane.pending) releaseQueuedSend(context.sessionId);'), 'sent when the lane drains');
});

test('campaign confirmation and handoff are single flight', () => {
  const js = pageRuntimeText();
  const confirmation = section(js, 'async function beginConstruction()', 'async function finalizeSelectedConstruction');
  const handoff = section(js, 'async function finalizeSelectedConstruction', 'function selectedIndexEntry');
  assert.ok(js.includes('campaignConfirmationPending: false'));
  assert.ok(confirmation.includes('if (state.campaignConfirmationPending) return;'));
  before(confirmation, 'state.campaignConfirmationPending = true;', 'await state.bridge.start_guided_campaign');
  assert.ok(confirmation.includes('state.campaignConfirmationPending = false;'));
  assert.ok(js.includes('campaignHandoffPending: false'));
  assert.ok(handoff.includes('if (state.campaignHandoffPending) return;'));
  before(handoff, 'state.campaignHandoffPending = true;', 'await state.bridge.finalize_campaign_construction');
  assert.ok(!handoff.includes('model_guidance'), 'no model guidance go-ahead (#561)');
  assert.ok(handoff.includes('state.campaignHandoffPending = false;'));
  assert.ok(confirmation.includes('control.disabled = true'));
  assert.ok(handoff.includes('control.disabled = true'));
});

test('streaming polls the authoritative projection only while pending', () => {
  const js = pageRuntimeText();
  for (const text of ['startProjectionPolling', 'stopProjectionPolling', 'player_projection', 'context.provisional']) {
    assert.ok(js.includes(text), text);
  }
  const stop = section(js, 'async function stop()', 'async function retry()');
  assert.ok(stop.includes('interrupt_provider_stream'));
  assert.ok(!stop.includes('stop_agent_session'));
  for (const command of ['async fn submit_session_input(', 'async fn manual_retry_session(', 'async fn start_dm_session(']) {
    assert.ok(rust.includes(command), command);
  }
});

test('the periodic index refresh does not starve stream heartbeats', () => {
  const periodic = section(pageRuntimeText(), 'async function init()', 'function wireControls()');
  before(periodic, 'if (anySessionIsWorking()) return;', 'void refreshNavigationIndexes();');
});

test('periodic navigation refreshes never overlap', () => {
  const js = pageRuntimeText();
  const periodic = section(js, 'async function init()', 'function wireControls()');
  const refresh = section(js, 'async function refreshNavigationIndexes()', 'function renderBuilderChatRail()');
  assert.ok(periodic.includes('}, 15000);'));
  for (const text of ['if (state.navigationRefreshBusy) return;', 'state.navigationRefreshBusy = true;',
    'await refreshCampaignIndex();', 'await refreshBuilderChats();', 'finally', 'state.navigationRefreshBusy = false;']) {
    assert.ok(refresh.includes(text), text);
  }
});

test('panel actions use a fresh authoritative revision', () => {
  const handler = section(pageRuntimeText(), "container.querySelectorAll('[data-panel-action-id]')",
    "container.querySelectorAll('[data-panel-size-id]')");
  assert.ok(handler.includes('expected_revision: actionSnapshot.revision'));
  before(handler, 'await state.bridge.snapshot(campaignId)', 'await state.bridge.execute_panel_action(');
});

test('projection polling preserves the stable chronology DOM and scroll', () => {
  const js = pageRuntimeText();
  const helper = section(js, 'function updateChronology(', 'async function renderBuilderSession(');
  for (const text of ['container.innerHTML === html', 'container.scrollHeight - container.scrollTop - container.clientHeight',
    'container.scrollTop = container.scrollHeight', 'story-card.expanded', 'data-chronology-key']) {
    assert.ok(helper.includes(text), text);
  }
  for (const [start, end] of [
    ['async function renderBuilderSession(', 'async function renderDMSession('],
    ['async function renderDMSession(', 'async function renderPlayerProjection('],
    ['async function renderPlayerProjection(', 'function wireMechanicsChoiceControls('],
  ]) {
    const renderer = section(js, start, end);
    assert.ok(hasCode(renderer, 'updateChronology(container,'), start);
    assert.ok(!renderer.includes('container.innerHTML ='), start);
  }
});

test('skill check cards render player-safe results and calculations', () => {
  const actor = { data: { name: 'Mira Sol' } };
  const [success, failure, advantage] = [
    checkPayload('perception', 12, {
      _adjusted_total: 19, _outcome: 'success', _modifier: 2, _guidance_bonus: 0, _lasting_d20_modifier: 0,
      _exhaustion_penalty: 0, _effective_advantage: false, _effective_disadvantage: false,
      _d20_test: { results: [17], total: 17, modifier: 2 }, actor,
    }),
    checkPayload('survival', 14, {
      _adjusted_total: 3, _outcome: 'failure', _modifier: 2, _d20_test: { results: [1], total: 1, modifier: 2 }, actor,
    }),
    checkPayload('insight', 15, {
      _adjusted_total: 22, _outcome: 'success', _modifier: 2, _guidance_bonus: 2, _lasting_d20_modifier: 1,
      _exhaustion_penalty: 0, _effective_advantage: true, _effective_disadvantage: false,
      _d20_test: { results: [4, 17], total: 17, modifier: 2 }, actor,
    }),
  ].map((payload, index) => frontend.toolResultMarkup(payload, ` data-chronology-key="check-${index}"`));
  for (const text of ['result-card-compact', 'Mira Sol', 'Perception check', 'Success',
    'Total</span><span class="result-card-value">19</span>', 'DC</span><span class="result-card-value">12</span>',
    'Roll</span><span class="result-card-value">17</span>']) {
    assert.ok(success.includes(text), text);
  }
  for (const text of ['result-card-compact', 'Failure', 'Total</span><span class="result-card-value">3</span>']) {
    assert.ok(failure.includes(text), text);
  }
  for (const text of ['D20 results</span><span class="result-card-value">4, 17</span>',
    'Roll mode</span><span class="result-card-value">Advantage</span>', 'Guidance</span><span class="result-card-value">2</span>',
    'Ongoing effects</span><span class="result-card-value">1</span>', 'Total</span><span class="result-card-value">22</span>']) {
    assert.ok(advantage.includes(text), text);
  }
  assert.ok(!advantage.includes('result-equation'));
});

test('skill check cards do not infer rejected or missing results', () => {
  const [rejected, missingSelected, cancelled] = [
    { tool_name: 'd20_test', parameters: { skill: 'perception', target_number: 12 },
      result: { status: 'rejected', context: { _adjusted_total: 21, _d20_test: { results: [19], total: 19, modifier: 2 } } } },
    checkPayload('insight', 13, { _outcome: 'success', _adjusted_total: 15, _effective_advantage: true,
      _d20_test: { results: [3, 14], total: null, modifier: 1 } }),
    checkPayload('survival', 11, { _outcome: 'failure', _adjusted_total: 9, _effective_advantage: true,
      _effective_disadvantage: true, _d20_test: { results: [5, 8], total: 8, modifier: 1 } }),
  ].map((payload) => frontend.toolResultMarkup(payload, ''));
  assert.ok(rejected.includes('Check not resolved'));
  assert.ok(!rejected.includes('Resolved'));
  assert.ok(!rejected.includes('Roll 19'));
  assert.ok(!rejected.includes('Total</span><strong>21</strong>'));
  assert.ok(missingSelected.includes('D20 results</span><span class="result-card-value">3, 14</span>'));
  assert.ok(missingSelected.includes('Roll mode</span><span class="result-card-value">Advantage</span>'));
  assert.ok(!missingSelected.includes('selected null'));
  assert.ok(missingSelected.includes('Total</span><span class="result-card-value">15</span>'));
  assert.ok(cancelled.includes('D20 results</span><span class="result-card-value">5, 8</span>'));
  assert.ok(cancelled.includes('Advantage and disadvantage cancel'));
});

test('a blank opening and an opening retry use specific recoverable states', () => {
  const js = pageRuntimeText();
  const dmRender = section(js, 'async function renderDMSession(campaignId,', 'async function renderPlayerProjection');
  const retryCard = section(js, 'function retryCardContent(', 'function wireRetryCard(');
  assert.ok(dmRender.includes('Game Master is opening the campaign'));
  assert.ok(dmRender.includes('opening narration is still in progress'));
  assert.ok(retryCard.includes('Campaign opening narration was interrupted'));
  assert.ok(retryCard.includes('The campaign is saved'));
  assert.ok(retryCard.includes("button('manual-retry', 'Manual Retry')"));
});

test('a committed handoff reports an opening interruption, not a start failure', () => {
  const js = pageRuntimeText();
  const start = section(js, 'async function finalizeSelectedConstruction', 'function selectedIndexEntry');
  assert.ok(js.includes('let handoffCommitted = false;'));
  assert.ok(js.includes('handoffCommitted = true;'));
  before(start, 'handoffCommitted = true;', 'hideConstructionPanel(false);');
  before(start, 'hideConstructionPanel(false);', 'startProjectionPolling(');
  assert.ok(js.includes("handoffCommitted ? 'Opening narration was interrupted' : 'Game Master could not start'"));
});

test('a preflight rejection keeps the ready interview visible', () => {
  const start = section(pageRuntimeText(), 'async function finalizeSelectedConstruction', 'function selectedIndexEntry');
  const failure = start.slice(start.lastIndexOf('} catch (e) {') + '} catch (e) {'.length);
  assert.ok(start.includes('} catch (e) {'));
  before(failure, 'if (handoffCommitted && selectedActivityMatches(openingActivity)) {', 'await refreshSelectedCampaign()');
});

test('navigation restores the guided interview before clearing the chronology', () => {
  const js = appText();
  const showHome = section(js, 'function showHome()', 'function ');
  const openCampaign = section(js, 'async function openCampaign', 'function updateLifecycleControls');
  assert.ok(showHome.includes('hideConstructionPanel(false);'));
  before(openCampaign, 'hideConstructionPanel(false);',
    'renderPlayerProjection(campaignId, openingSessionId, { loadPanels: false, opening })');
});

test('a guided campaign resume selects the highest construction revision', () => {
  const messages = [
    { sequence: 17, kind: 'evidence', content: { kind: 'campaign_interview_state', construction_revision: 8, current_step: 'ready' } },
    { sequence: 3, kind: 'evidence', content: { kind: 'campaign_interview_state', construction_revision: 1, current_step: 'ruleset' } },
  ];
  assert.deepEqual(JSON.parse(JSON.stringify(frontend.latestCampaignInterviewState(messages))), messages[0].content);
});

test('session submission maps internal fields to Tauri arguments', () => {
  const bridge = section(pageRuntimeText(), 'submit_session_input: (command) =>', 'ingest_builder_sources:');
  assert.ok(bridge.includes("invoke('submit_session_input', {"));
  for (const [tauriName, internalName] of [['sessionId', 'session_id'], ['turnId', 'turn_id'], ['attemptId', 'attempt_id'],
    ['messageId', 'message_id'], ['userText', 'user_text'], ['allowPublicWeb', 'allow_public_web']]) {
    assert.ok(bridge.includes(`${tauriName}: command.${internalName}`), tauriName);
  }
  assert.ok(!bridge.includes("invoke('submit_session_input', command)"));
  const submit = section(rust, 'async fn submit_session_input(', '#[tauri::command]');
  assert.ok(submit.includes('ooc_text: Option<String>'));
  assert.ok(submit.includes('"ooc_text": ooc_text'));
});

test('a durable mechanics choice is owner projected and explicitly resolved', () => {
  const js = pageRuntimeText();
  for (const text of ["invoke('resolve_mechanics_choice'", "kind === 'mechanics_choice'",
    'data-action="resolve-mechanics-choice"', 'wireMechanicsChoiceControls(container)']) {
    assert.ok(js.includes(text), text);
  }
  assert.ok(rust.includes('fn resolve_mechanics_choice('));
  assert.ok(rust.includes('resolve_mechanics_choice,'));
  assert.ok(read('app.css').includes('.mechanics-choice-card'));
  assert.ok(!js.includes('Math.random'));
});
