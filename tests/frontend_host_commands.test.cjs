// The page's side of the host command contract. host-commands.js lists every desktop host
// command with its arguments (src-tauri's host_command_contract test checks that list against
// the host). These checks hold every page script to that list: the bridge sends only listed
// commands with listed arguments and every required one, the page calls only bridge methods that
// exist, no script calls the host except through SylviaHost, and the WebUI's command mapping
// names listed commands.
'use strict';
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const { FRONTEND, read } = require('./frontend_sources.cjs');

function loadHost(window = {}) {
  const context = vm.createContext({ window });
  vm.runInContext(read('host-commands.js'), context, { filename: 'host-commands.js' });
  return window.SylviaHost;
}

const { COMMANDS } = loadHost();
const required = (name) => COMMANDS[name].filter((arg) => !arg.endsWith('?'));
const accepted = (name) => COMMANDS[name].map((arg) => arg.replace(/\?$/, ''));
const scripts = fs.readdirSync(FRONTEND).filter((name) => name.endsWith('.js'));

// A value for any argument: every field a bridge method reads from it is present.
const anything = () => new Proxy({}, { get: (_target, key) => (key === Symbol.toPrimitive ? () => 'x'
  : key === 'then' ? undefined : 'x') });

// Calls every bridge method once with stand-in arguments and records what reaches the transport.
function bridgeCalls() {
  const calls = [];
  const window = { __TAURI__: { core: { invoke: async (command, args) => { calls.push({ command, args }); return {}; } } } };
  const bridge = loadHost(window).createBridge();
  const methods = Object.keys(bridge);
  for (const method of methods) {
    const before = calls.length;
    const fn = bridge[method];
    const args = Array.from({ length: Math.max(fn.length, 4) }, anything);
    void fn(...args);
    // A method that passes its argument straight through sends that object: give it the listed
    // arguments instead, so the call is judged like the others.
    for (const call of calls.slice(before)) {
      if (call.args && args.includes(call.args)) {
        call.args = Object.fromEntries(accepted(call.command).map((arg) => [arg, 'x']));
        call.passthrough = true;
      }
    }
    assert.ok(calls.length > before, `bridge method ${method} sends no host command`);
    for (const call of calls.slice(before)) call.method = method;
  }
  return { calls, methods };
}

test('every host command has a unique name and plain camelCase arguments', () => {
  assert.ok(Object.isFrozen(COMMANDS));
  assert.ok(Object.keys(COMMANDS).length > 100);
  for (const [name, args] of Object.entries(COMMANDS)) {
    assert.match(name, /^[a-z][a-z0-9_]*$/, name);
    assert.ok(Array.isArray(args), name);
    for (const arg of args) assert.match(arg, /^[a-z][A-Za-z0-9]*\??$/, `${name}: ${arg}`);
    assert.equal(new Set(accepted(name)).size, args.length, `${name} lists an argument twice`);
  }
});

test('the bridge sends only listed commands, only listed arguments, and every required one', () => {
  const { calls } = bridgeCalls();
  for (const { method, command, args = {} } of calls) {
    assert.ok(Object.hasOwn(COMMANDS, command), `${method} sends ${command}, which is not a host command`);
    for (const key of Object.keys(args)) {
      assert.ok(accepted(command).includes(key), `${method} sends ${command} the unknown argument ${key}`);
    }
    for (const key of required(command)) {
      assert.ok(args[key] !== undefined, `${method} sends ${command} without its required argument ${key}`);
    }
  }
});

test('a session submission reaches the host with each field under its host argument name', async () => {
  const calls = [];
  const window = { __TAURI__: { core: { invoke: async (command, args) => { calls.push({ command, args }); return {}; } } } };
  await loadHost(window).createBridge().submit_session_input({
    session_id: 'session', turn_id: 'turn', attempt_id: 'attempt', message_id: 'message', user_text: 'Knock.',
    ooc_text: 'Keep it brief', allow_public_web: false,
  });
  assert.equal(calls.length, 1);
  assert.equal(calls[0].command, 'submit_session_input');
  assert.deepEqual({ ...calls[0].args }, {
    sessionId: 'session', turnId: 'turn', attemptId: 'attempt', messageId: 'message', userText: 'Knock.',
    oocText: 'Keep it brief', allowPublicWeb: false, builderStart: false, playerActionId: null,
    automaticResponse: false, redirectInterruptionId: null, discardInterruption: false, campaignEndingChoice: null,
  });
});

test('an unknown command is refused before it reaches the host', async () => {
  const sent = [];
  const host = loadHost({});
  const invoke = host.using(async (command, args) => { sent.push([command, args]); return 'ok'; });
  await assert.rejects(invoke('no_such_command', {}), /unknown_host_command: no_such_command/);
  assert.equal(await invoke('campaign_index'), 'ok');
  assert.deepEqual(sent, [['campaign_index', undefined]], 'a call without arguments passes none on');
});

test('without a transport there is no bridge', () => {
  assert.equal(loadHost({}).createBridge(), null);
  assert.equal(loadHost({}).transport(), null);
});

test('every bridge method the page calls exists', () => {
  const { methods } = bridgeCalls();
  const panelMethods = ['snapshot', 'campaign_panels', 'player_action_availability', 'preview_panel_action',
    'queue_panel_action', 'queue_weapon_reload', 'queue_sequence_operation', 'panel_action_receipt'];
  const known = new Set([...methods, ...panelMethods]);
  const used = new Map();
  for (const name of scripts) {
    for (const match of read(name).matchAll(/\bstate\.bridge\??\.([A-Za-z_]\w*)/g)) {
      if (!used.has(match[1])) used.set(match[1], name);
    }
  }
  assert.ok(used.size > 100, `found only ${used.size} bridge calls`);
  for (const [method, name] of used) assert.ok(known.has(method), `${name} calls state.bridge.${method}, which the bridge lacks`);
});

test('every host command a page script names is a listed command', () => {
  let named = 0;
  for (const name of scripts) {
    for (const match of read(name).matchAll(/\b(?:invoke|native)\(\s*'([a-z_0-9]+)'/g)) {
      named += 1;
      assert.ok(Object.hasOwn(COMMANDS, match[1]), `${name} calls ${match[1]}, which is not a host command`);
    }
  }
  assert.ok(named > 100);
});

test('page scripts reach the desktop host only through SylviaHost', () => {
  const raw = /__TAURI__\??\.core\??\.invoke|__TAURI_INTERNALS__\??\.invoke/;
  for (const name of scripts.filter((script) => script !== 'host-commands.js')) {
    const text = read(name);
    // Never called directly ...
    assert.doesNotMatch(text, new RegExp(`(?:${raw.source})\\s*\\(`), `${name} calls the host's invoke directly`);
    // ... and a script that keeps the host's invoke in a name only hands it to SylviaHost.using.
    for (const match of text.matchAll(new RegExp(`(?:const|let|var)\\s+(\\w+)\\s*=[^;]*(?:${raw.source})`, 'g'))) {
      if (/SylviaHost\.using\(/.test(match[0])) continue;
      const held = match[1];
      assert.doesNotMatch(text, new RegExp(`\\b${held}\\s*\\(`), `${name} calls ${held} directly`);
      assert.match(text, new RegExp(`SylviaHost\\.using\\(${held}\\)`), `${name} keeps ${held} without SylviaHost.using`);
    }
    if (raw.test(text)) assert.match(text, /SylviaHost\.using\(/, name);
  }
});

test('every page that reaches the host loads host-commands.js first', () => {
  for (const [page, script] of [['app.html', 'app.js'], ['panel.html', 'app.js'], ['audit.html', 'audit.js'],
    ['update-recovery.html', 'update-recovery.js']]) {
    const order = Array.from(read(page).matchAll(/<script\s+src="([^"]+)"/g), (match) => match[1]);
    assert.ok(order.includes('host-commands.js'), `${page} does not load host-commands.js`);
    assert.ok(order.indexOf('host-commands.js') < order.indexOf(script), `${page} loads ${script} before host-commands.js`);
  }
  const inventory = JSON.parse(fs.readFileSync(path.join(FRONTEND, '../webui-data-files.json'), 'utf8'));
  assert.ok(inventory.files.includes('host-commands.js'), 'the WebUI serves host-commands.js');
});

test('the WebUI command mapping names listed commands and real bridge methods', () => {
  const text = read('webui-bridge.js');
  const uploads = text.match(/const uploads = \{([\s\S]*?)\n  \};/)[1];
  const uploaded = Array.from(uploads.matchAll(/^\s*([a-z_]+):/gm), (match) => match[1]);
  const exported = Array.from(text.match(/const exports = new Set\(\[([\s\S]*?)\]\)/)[1].matchAll(/'([a-z_]+)'/g), (match) => match[1]);
  assert.ok(uploaded.length >= 4 && exported.length >= 4);
  for (const command of [...uploaded, ...exported]) {
    assert.ok(Object.hasOwn(COMMANDS, command), `webui-bridge.js maps ${command}, which is not a host command`);
  }
  const { methods } = bridgeCalls();
  const removed = Array.from(text.match(/for \(const key of \[([\s\S]*?)\]\)\s*delete bridge\[key\]/)[1].matchAll(/'([a-z_]+)'/g),
    (match) => match[1]);
  for (const method of removed) assert.ok(methods.includes(method), `webui-bridge.js removes ${method}, which the bridge lacks`);
});
