const {test} = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

// The authority's answers and the player's projections at each stage are a recording of a real
// admitted package on a real SQLite authority (crates/sylvia-app/tests/vectors/audit_saved_choice,
// recorded from the 0.4.1 owner): crates/sylvia-app/tests/audit_saved_choice.rs replays it on the
// Rust authority and requires every answer, projection and the final database to be the same.
// Here the frontend renders those projections and must send the recorded command.
const recording = JSON.parse(fs.readFileSync(path.join(__dirname,
  '../crates/sylvia-app/tests/vectors/audit_saved_choice/runs.json'), 'utf8'));
const recorded = name => {
  const step = recording.steps.find(item => item.name === name);
  assert(step, name);
  return step;
};
const projections = name => recorded(name).outcome.ok;

test('real saved choice commitment removes the generic receipt and retains reopened state and narration', () => {
  let resolutions = 0;
  const invoke = (mode, command) => {
    if (mode === 'init') return {projections: projections('the projection with the saved choice')};
    if (mode === 'resolve') {
      const step = recorded(resolutions === 0 ? 'the choice answered' : 'the answer retried');
      resolutions += 1;
      // The frontend's command is the recorded one, field for field; its resolution id is its own.
      assert.deepEqual({campaign_id: command.campaignId, action_id: command.actionId,
        expected_revision: command.expectedRevision, choice_id: command.choiceId,
        option_id: command.optionId, choice_sequence: command.choiceSequence},
      {campaign_id: step.command.campaign_id, action_id: step.command.action_id,
        expected_revision: step.command.expected_revision, choice_id: step.command.choice_id,
        option_id: step.command.option_id, choice_sequence: step.command.choice_sequence});
      assert.equal(typeof command.resolutionId, 'string');
      const receipt = step.outcome.ok;
      // Each committed action of this campaign advances its revision by one, so the resulting
      // revision counts its actions; a retry that recommitted would move it on.
      return {status: receipt.status, revision: receipt.resulting_revision,
        action_count: receipt.resulting_revision, projections: projections('the projection after the commit')};
    }
    if (mode === 'narrate') return {projections: projections('the projection after the response')};
    if (mode === 'reopen') return {projections: projections('the projection after the reopen')};
    throw new Error(mode);
  };
  const source = fs.readFileSync(path.join(__dirname, '../src-tauri/frontend/app.js'), 'utf8');
  const sandbox = {window: {}, document: {addEventListener() {}}};
  vm.runInNewContext(source.replace('    toolResultMarkup,', '    toolResultMarkup, renderProjection,'), sandbox);
  const api = sandbox.window.SylviaGMFrontend;
  const pending = invoke('init');
  const savedChoice = pending.projections.find(p => p.kind === 'mechanics_choice');
  assert(savedChoice);
  const pendingHTML = pending.projections.map(p => api.renderProjection(p)).join('');
  assert.match(pendingHTML, /Ground the signal/);
  assert.match(pendingHTML, /The relay hums/);
  const choice = savedChoice.safe_payload;
  const button = {dataset: {actionId: choice.action_id, basisRevision: String(choice.basis_revision),
    choiceId: choice.choice_id, optionId: 'ground', choiceSequence: String(choice.choice_sequence || 0)}, disabled: false};
  let command, committed, currentHTML, narrated;
  const container = {querySelectorAll: () => [button]};
  const context = {
    state: {activeCampaignId: 'campaign-runtime', activeSessionId: 'local-seeded-narration', bridge: {
      resolve_mechanics_choice: async value => { command = value; committed = invoke('resolve', value); return committed; },
    }},
    replaceClickHandler: (node, handler) => { node.click = handler; },
    renderPlayerProjection: async () => { currentHTML = committed.projections.map(p => api.renderProjection(p)).join(''); },
    respondToPlayerAction: async (...args) => { assert.deepEqual(args, ['campaign-runtime', 'local-seeded-narration', choice.action_id]); narrated = invoke('narrate'); },
  };
  const start = source.indexOf('  function wireMechanicsChoiceControls(');
  const end = source.indexOf('  function renderProjection(', start);
  vm.runInNewContext(source.slice(start, end), context);
  context.wireMechanicsChoiceControls(container);
  return button.click().then(() => {
    assert.equal(committed.status, 'committed');
    assert.equal(committed.revision, 1);
    assert.equal(committed.action_count, 1);
    assert.match(currentHTML, /The relay hums/);
    assert.doesNotMatch(currentHTML, /mechanics-choice-card|Operation |Advance|<summary>Details|tool-card/);
    const receipt = committed.projections.find(p => p.kind === 'tool_card');
    assert(receipt, 'Committed evidence must remain persisted even though the generic receipt is silent.');
    assert.equal(api.renderProjection(receipt), '');
    assert.equal(invoke('resolve', command).action_count, 1, 'Retry must not recommit.');
    const reopened = invoke('reopen');
    assert.deepEqual(reopened, narrated);
    const html = reopened.projections.map(p => api.renderProjection(p)).join('');
    assert.match(html, /The relay hums/);
    assert.match(html, /The grounded relay steadies/);
    assert.doesNotMatch(html, /Operation |Advance|<summary>Details|mechanics-choice-card|tool-card/);
    const target = process.env.SYLVIA_RECEIPT_EVIDENCE;
    if (target) fs.writeFileSync(target, JSON.stringify({layer: 'source frontend VM + recorded real admitted SQLite authority (audit_saved_choice); seeded local narration; no browser/native/provider',
      command, pending, committed, reopened, committed_html: currentHTML, reopened_html: html,
      status: 'PASS'}, null, 2));
  });
});
