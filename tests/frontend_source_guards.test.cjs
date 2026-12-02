// Source guards for product and safety properties of the host renderer, kept without Python:
// they were tests/test_network_graph_frontend.py and tests/test_tactical_grid_frontend.py.
// Only the checks that guard a decision or a safety property are kept (the host names no
// rules; previews come from the owner's projection, never a client estimate; panel actions
// send only declared selections at the current revision; identities are escaped before they
// reach a selector; the desktop bridge carries the selection without another route to the
// data). Plain wording and styling pins were not carried over.
'use strict';
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { appText } = require('./frontend_sources.cjs');

const frontend = path.join(__dirname, '../src-tauri/frontend');
const script = appText();

// Python's text.split(start, 1)[1].split(end, 1)[0].
function between(text, start, end) {
  const from = text.indexOf(start);
  assert.notEqual(from, -1, `missing ${start}`);
  const rest = text.slice(from + start.length);
  const to = end === undefined ? -1 : rest.indexOf(end);
  return to === -1 ? rest : rest.slice(0, to);
}

test('the network graph renderer names no intrusion mechanics', () => {
  const renderer = between(script, 'function renderNetworkGraphPanel(', 'function wireNetworkGraph(');
  assert.ok(script.includes("surface.renderer === 'network_graph'"));
  for (const forbidden of ['hack difficulty', 'intrusion roll', 'privilege calculation']) {
    assert.ok(!renderer.toLowerCase().includes(forbidden), forbidden);
  }
});

test('cross-surface navigation escapes projected identities before selecting them', () => {
  assert.ok(script.includes('state.crossSurfaceFocus'));
  assert.ok(script.includes('openBoundSurface('));
  assert.ok(script.includes('CSS.escape(button.dataset.networkPhysicalEntity)'));
  assert.ok(script.includes('CSS.escape(button.dataset.networkReturnNode)'));
});

test('the tactical grid names no ruleset assumptions', () => {
  const dispatch = between(script, 'function panelContent(', '\n  }\n');
  assert.ok(dispatch.includes("if (['tactical_grid', 'coordinate_map'].includes(surface.renderer)) {"));
  assert.ok(dispatch.includes('return renderTacticalGridPanel(surface.data, surface.id);'));
  // Reviewed labels that show a selected package's own data; the grid itself names no rules.
  const neutral = script
    .replace("parameters.kind === 'saving_throw' ? 'Saving throw' :", '')
    .replace('`Saving throws: ${character.saving_throw_proficiencies', '');
  for (const assumption of ['armor class', 'saving throw', 'spell slot', 'hit points']) {
    assert.ok(!neutral.toLowerCase().includes(assumption), assumption);
  }
});

test('tactical previews come from the owner projection, never a client estimate', () => {
  const preview = between(script, 'function tacticalMapPreviewDetails(', 'function renderTacticalGridPanel(');
  for (const field of ['mapPreview.path?.points', 'mapPreview.ray?.contacts', 'mapPreview.exposure?.cover_ids',
    'mapPreview.crossed_zones']) {
    assert.ok(preview.includes(field), field);
  }
  assert.ok(!script.includes('tacticalClientPreview'));
  assert.ok(!script.includes('tacticalLineCells'));
  assert.ok(!preview.includes('execute_panel_action'));
});

test('a panel action rechecks authority and sends only its declared selection', () => {
  const binder = between(script, 'function tacticalActionSelection(', 'function panelContent(');
  const handler = between(between(script, 'function renderRulesetPanelProjection('),
    "container.querySelectorAll('[data-panel-action-id]')", "container.querySelectorAll('[data-panel-size-id]')");
  for (const fragment of ['Object.values(bindings)', 'selected[source]', "if (source === 'path') return", 'map_revision']) {
    assert.ok(binder.includes(fragment), fragment);
  }
  const flat = handler.split(/\s+/).join(' ');
  for (const fragment of ['const campaignId = state.activeCampaignId', 'await state.bridge.snapshot(campaignId)',
    'const selection = JSON.parse(JSON.stringify(panelActionSelection(surface, action, '
      + 'button.dataset.panelActorId, button.dataset.panelPieceId)));',
    'expected_revision: actionSnapshot.revision', 'selection,', 'await renderRulesetPanels(campaignId, true)']) {
    assert.ok(flat.includes(fragment), fragment);
  }
});

test('the desktop bridge carries the selection with no other route to the data', () => {
  const rust = fs.readFileSync(path.join(__dirname, '../src-tauri/src/lib.rs'), 'utf8');
  const command = between(rust, 'fn execute_panel_action(', '#[tauri::command]');
  for (const fragment of ['selection: Option<Value>', '"selection": selection', '"session_id": session_id',
    '"execute_panel_action"']) {
    assert.ok(command.includes(fragment), fragment);
  }
  assert.ok(!command.toLowerCase().includes('sqlite'));
});
