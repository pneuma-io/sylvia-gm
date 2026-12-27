// Source guards for product and safety properties of the host renderer, kept without Python:
// they were tests/test_network_graph_frontend.py and tests/test_tactical_grid_frontend.py.
// Only checks with no behavioural test elsewhere are kept (the network graph names no
// intrusion mechanics; identities are escaped before they reach a selector; the desktop bridge
// carries the selection without another route to the data; the desktop host passes a
// submission's out-of-character note on to the owner; what one page script takes from another
// is there, which the type check can't see).
'use strict';
const { test } = require('node:test');
const assert = require('node:assert/strict');
const { appText, hostSource, locate } = require('./frontend_sources.cjs');

const script = appText();

// The text after `start` up to `end` (or to the end), both matched by their tokens.
function between(text, start, end) {
  const from = locate(text, start);
  assert.ok(from, `missing ${start}`);
  const rest = text.slice(from.at + from.length);
  const to = end === undefined ? null : locate(rest, end);
  return to ? rest.slice(0, to.at) : rest;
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

test('the desktop bridge carries the selection with no other route to the data', () => {
  const rust = hostSource();
  const command = between(rust, 'fn execute_panel_action(', '#[tauri::command]');
  for (const fragment of ['selection: Option<Value>', '"selection": selection', '"session_id": session_id',
    '"execute_panel_action"']) {
    assert.ok(command.includes(fragment), fragment);
  }
  assert.ok(!command.toLowerCase().includes('sqlite'));
});

test('the desktop host passes a submission\'s out-of-character note on to the owner', () => {
  const submit = between(hostSource(), 'async fn submit_session_input(', '#[tauri::command]');
  assert.ok(submit.includes('ooc_text: Option<String>'));
  assert.ok(submit.includes('"ooc_text": ooc_text'));
});

test('everything one page script takes from another is offered by it', () => {
  const offered = new Map(
    [...script.matchAll(/window\.(Sylvia\w+) = (?:Object\.freeze\()?\{([\s\S]*?)\}\)?;/g)].map((found) => [found[1], new Set(found[2].match(/[\w$]+/g))]),
  );
  const taken = [
    ...script.matchAll(/const \{([^}]*)\} = window\.(Sylvia\w+);/g),
    ...script.matchAll(/lateBound\(\s*'(Sylvia\w+)',\s*\[([^\]]*)\]/g),
  ].map(([, first, second]) => (first.startsWith('Sylvia') ? [first, second] : [second, first]));
  assert.ok(taken.length > 50, 'the page scripts were read');
  const missing = taken.flatMap(([from, names]) =>
    offered.has(from)
      ? names
          .split(',')
          .map((name) => name.replace(/:.*/s, '').replace(/['\s]/g, ''))
          .filter((name) => name && !offered.get(from).has(name))
          .map((name) => `${from}.${name}`)
      : [],
  );
  assert.deepEqual(missing, []);
});
