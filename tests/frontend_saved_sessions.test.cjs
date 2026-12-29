// Execute the real renderer with synthetic bridge responses and a minimal DOM.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const { webcrypto } = require('node:crypto');
const path = require('node:path');
const { runFrontend } = require('./frontend_sources.cjs');

function deferred() {
  let resolve, reject;
  const promise = new Promise((yes, no) => { resolve = yes; reject = no; });
  return { promise, resolve, reject };
}

function element() {
  const attributes = new Map();
  const classes = new Set();
  const listeners = new Map();
  return {
    value: '', textContent: '', innerHTML: '', dataset: {}, style: { setProperty(name, value) { this[name] = value; } }, options: [], children: [],
    disabled: false, hidden: false, open: false, scrollTop: 0, scrollHeight: 0, clientHeight: 100,
    classList: {
      add: (...names) => names.forEach((name) => classes.add(name)),
      remove: (...names) => names.forEach((name) => classes.delete(name)),
      contains: (name) => classes.has(name), toggle() {},
    },
    setAttribute: (key, value) => attributes.set(key, value),
    getAttribute: (key) => attributes.get(key),
    removeAttribute: (key) => attributes.delete(key),
    querySelectorAll: () => [], querySelector: () => null,
    addEventListener(type, handler) {
      if (!listeners.has(type)) listeners.set(type, new Set());
      listeners.get(type).add(handler);
    },
    removeEventListener(type, handler) { listeners.get(type)?.delete(handler); },
    listenerCount(type) { return listeners.get(type)?.size || 0; },
    dispatchEvent(event) {
      event.target ||= this;
      for (const handler of listeners.get(event.type) || []) handler(event);
      return !event.defaultPrevented;
    },
    setCustomValidity(message) { this.validationMessage = message; },
    reportValidity() { this.validityReports = (this.validityReports || 0) + 1; return !this.validationMessage; },
    focus() { this.focused = true; }, contains: () => false,
    setSelectionRange(start, end) { this.selectionStart = start; this.selectionEnd = end; },
    appendChild(child) { this.children.push(child); child.parentElement = this; },
    replaceChildren(...children) { this.children = children; },
    replaceWith(next) {
      const parent = this.parentElement;
      parent.children[parent.children.indexOf(this)] = next;
      next.parentElement = parent;
    },
    remove() { this.parentElement.children = this.parentElement.children.filter((child) => child !== this); },
    get lastElementChild() { return this.children.at(-1); },
  };
}

function harness(savedStorage = new Map(), { shippedDom = false } = {}) {
  const clipboard = [];
  const nodes = new Map();
  const shippedIds = new Set(Array.from(fs.readFileSync(
    path.join(__dirname, '../src-tauri/frontend/app.html'), 'utf8'
  ).matchAll(/\bid="([^"]+)"/g), (match) => match[1]));
  const node = (id) => {
    if (shippedDom && !shippedIds.has(id)) return null;
    if (!nodes.has(id)) nodes.set(id, element());
    return nodes.get(id);
  };
  // Shell wiring needs the composer's actual parent relationships and measurable geometry.
  const composer = element();
  composer.querySelector = (selector) => selector === '.composer-footer' ? { offsetHeight: 32 } : null;
  const chronology = { clientHeight: 800, querySelector: () => ({ offsetHeight: 48 }) };
  node('session-status-text').offsetHeight = 0;
  node('player-input').closest = (selector) => selector === '.input-composer' ? composer :
    selector === '.chronology-col' ? chronology : null;
  node('player-input').getBoundingClientRect = () => ({
    width: 600, height: parseFloat(node('player-input').style.height) || 58,
  });
  const timers = new Map();
  let timerId = 0;
  const clock = { ahead: 0 };
  const storage = {
    getItem: (key) => savedStorage.get(key) ?? null,
    setItem: (key, value) => savedStorage.set(key, value),
    removeItem: (key) => savedStorage.delete(key),
  };
  // In-app confirmations (askInApp) open a <dialog>. The stand-in answers it as a player would: it
  // types the answer's value, and Confirm only counts when the dialog left it enabled.
  const dialogs = [];
  const answers = { answer: () => ({}) };
  const dialogElement = (result) => {
    let html = '';
    const input = element();
    const confirm = element();
    input.select = () => {};
    Object.defineProperty(result, 'innerHTML', { get: () => html, set(value) { html = value; } });
    result.querySelector = (selector) => selector === 'input' ? (html.includes('<input') ? input : null)
      : selector === 'button[value="confirm"]' ? confirm : null;
    result.close = (value = '') => {
      result.open = false;
      result.returnValue = value;
      result.dispatchEvent({ type: 'close' });
    };
    result.showModal = () => {
      result.open = true;
      dialogs.push(html);
      const answer = answers.answer(html, input.value);
      Promise.resolve().then(() => {
        if (answer && answer.value !== undefined) {
          input.value = answer.value;
          input.dispatchEvent({ type: 'input' });
        }
        result.close(answer && answer.confirm !== false && !confirm.disabled ? 'confirm' : 'cancel');
      });
    };
  };
  const document = {
    getElementById: node, querySelectorAll: () => [],
    querySelector: selector => selector === '[data-chatgpt-action="add_model"]' ? element()
      : selector === '.settings-content' ? node('settings-content-test') : null,
    addEventListener() {}, body: element(), activeElement: null,
    createElement(tag) {
      const result = element();
      if (tag === 'dialog') dialogElement(result);
      if (tag === 'template') {
        result.content = { children: [] };
        Object.defineProperty(result, 'innerHTML', { set(html) {
          const child = element();
          child.innerHTML = child.outerHTML = html;
          result.content.children = html ? [child] : [];
        } });
      }
      return result;
    },
  };
  const context = {
    window: {
      addEventListener() {}, requestAnimationFrame() {},
      // The browser's own boxes are never used; confirmations are in-app dialogs.
      prompt: () => { throw new Error('window.prompt must not be used'); },
      confirm: () => { throw new Error('window.confirm must not be used'); },
      alert: () => { throw new Error('window.alert must not be used'); },
    },
    navigator: { clipboard: { writeText: async (text) => { clipboard.push(text); } } },
    document, sessionStorage: storage, localStorage: storage,
    crypto: webcrypto, console, AbortController,
    Date: class extends Date { static now() { return super.now() + clock.ahead; } },
    setInterval: (fn, ms) => { const id = ++timerId; timers.set(id, { fn, ms, repeats: true }); return id; },
    clearInterval: (id) => timers.delete(id),
    setTimeout: (fn, ms) => { const id = ++timerId; timers.set(id, { fn, ms }); return id; },
    clearTimeout: (id) => timers.delete(id),
    requestAnimationFrame() {}, cancelAnimationFrame() {},
  };
  context.setTimeout ||= setTimeout;
  context.clearTimeout ||= clearTimeout;
  context.window.innerWidth = 1400;
  // Expose existing private entry points for the test, without changing their implementation.
  runFrontend(context, { scripts: ['panel-workspace.js', 'shot-playback.js', 'panel-host.js', 'dictation.js'],
    inject: [['dictation', 'window.sessionTest = { getDictation: () => dictation };']],
    expose: { sessionTest: [
      'state', 'openBuilderChat', 'openCampaign', 'openReadyCampaign', 'showHome', 'refreshSelectedCampaign', 'submitInput',
      'stop', 'retry', 'reconnect', 'initDictation', 'createHostBridge', 'editQueuedSend',
      'signalActiveStreamDisconnect', 'restoreDisconnectedStream', 'renderBuilderSession',
      'renderDMSession', 'ensureSessionActivity', 'finalizeSelectedConstruction', 'renameBuilderChat',
      'deleteBuilderChat', 'setBuilderArchived', 'setCampaignArchived', 'archiveSelectedCampaign', 'renderHome', 'renderBuilderChatRail',
      'deleteReusableLibraryEntry', 'respondToPlayerAction', 'goOnNow', 'resumeSelectedSession', 'openBuilderMode',
      'showSettingsTab', 'closeSettings', 'updateChatGPTConnection', 'selectChatGPTModel',
      'refreshAdminAudit', 'exportAdminAudit', 'selectDiscoveredProviderModel', 'exportSelectedCampaign',
      'toggleAdminAudit', 'copyVisibleAdminAudit',
      'setSidebarCollapsed', 'initSidebarResize', 'wireControls', 'savePanelLayout',
      'saveSelectedProvider',
      'renderSessionModelState', 'renderReasoningPicker', 'switchSessionReasoning', 'switchSelectedSessionModel',
      'wireBuilderQuestionForms', 'wireBuilderStopCard',
      'refreshCampaignIndex', 'refreshNavigationIndexes', 'retryCardContent',
    ] } });
  const api = context.window.sessionTest;
  api.state.campaignIndexStatus = 'ready';
  api.state.builderChats = ['a', 'b'].map((id) => ({
    display_name: `Builder ${id}`, session: {
      session_id: id, role: 'builder', status: 'active', provider_id: 'test', model_id: 'test',
    },
  }));
  const calls = { submissions: [], steering: [], stop: [], heartbeat: [], disconnect: [], reconnect: [] };
  const pending = new Map();
  api.state.bridge = {
    session_context: async (id) => ({ messages: [{ kind: 'talk', message_id: id, content: { text: `Answer ${id}` } }] }),
    builder_chat_index: async () => api.state.builderChats,
    campaign_index: async () => api.state.campaigns,
    submit_session_input(command) {
      calls.submissions.push(command);
      const wait = deferred(); pending.set(command.attempt_id, wait); return wait.promise;
    },
    steer_session: async (...args) => calls.steering.push(args),
    interrupt_provider_stream: async (...args) => calls.stop.push(args),
    provider_stream_heartbeat: async (...args) => {
      calls.heartbeat.push(args); return { attachment_generation: 1 };
    },
    disconnect_provider_stream: async (...args) => calls.disconnect.push(args),
    reconnect_provider_stream: async (...args) => {
      calls.reconnect.push(args); return { attachment_generation: 2 };
    },
    provider_stream_status: async () => ({ status: 'active' }),
  };
  return { ...api, calls, pending, node, timers, clock, window: context.window, storage: savedStorage, clipboard,
    makeElement: element, dialogs,
    set answerDialog(answer) { answers.answer = answer; },
    flush: async () => { for (let n = 0; n < 15; n++) await Promise.resolve(); } };
}

test('startup controls bind against the shipped page without requiring removed elements', () => {
  const h = harness(new Map(), { shippedDom: true });
  assert.doesNotThrow(() => h.wireControls());
  assert.equal(h.node('player-input').style.height, '58px');
  assert.equal(h.node('composer-resize-handle').getAttribute('aria-valuenow'), '58');
});

function reasoningContext(overrides = {}) {
  return {
    messages: [],
    model_state: { current: { provider_id: 'test', model_id: 'test' }, once: null },
    reasoning_state: { current: null, once: null, provider_id: 'test', model_id: 'test',
      supported: ['low', 'high', 'xhigh', 'max'], scope: 'mode_default',
      valid: true, effective_request: 'xhigh', ...overrides },
  };
}

async function reasoningHarness(context = reasoningContext()) {
  const h = harness();
  h.state.modelChoices = [{ provider_id: 'test', model_id: 'test',
    supported_reasoning_efforts: ['low', 'high', 'xhigh', 'max'],
    reasoning_mode_defaults: { dm: 'high', builder: 'xhigh' } }];
  h.state.bridge.session_context = async () => context;
  await h.openBuilderChat('a');
  return h;
}

test('archive and restore keep the same Builder and draft, with explicit resume', async () => {
  const h = harness(new Map(), { shippedDom: true });
  await h.openBuilderChat('a');
  h.node('player-input').value = 'Unsent synthetic draft';
  h.state.bridge.archive_builder_chat = async (id) => {
    const chat = h.state.builderChats.find(item => item.session.session_id === id);
    return { ...chat, session: { ...chat.session, status: 'stopped' } };
  };
  h.state.bridge.restore_builder_chat = async (id) => {
    const chat = h.state.builderChats.find(item => item.session.session_id === id);
    return { ...chat, session: { ...chat.session, status: 'active' } };
  };
  await h.setBuilderArchived('a', true);
  assert.equal(h.state.view, 'home');
  assert.doesNotMatch(h.node('builder-chat-rail').innerHTML, /data-builder-session-id="a"/);
  assert.match(h.node('archived-items-list').innerHTML, /data-restore-builder="a"/);
  await h.openBuilderChat('a');
  assert.equal(h.state.activeSessionId, null, 'opening an archived item must not resume it');
  assert.match(h.node('archive-action-status').textContent, /Restore/);
  await h.setBuilderArchived('a', false);
  assert.equal(h.state.activeSessionId, null);
  await h.openBuilderChat('a');
  assert.equal(h.node('player-input').value, 'Unsent synthetic draft');
  assert.equal(h.calls.submissions.length, 0);
});

test('archive failure stays visible and late completion preserves current navigation', async () => {
  const h = harness();
  h.state.bridge.archive_builder_chat = async () => { throw Error('private transport detail'); };
  await h.setBuilderArchived('a', true);
  assert.match(h.node('builder-archive-status').textContent, /Archive failed/);
  assert.doesNotMatch(h.node('builder-archive-status').textContent, /private transport/);
  assert.match(h.node('builder-chat-rail').innerHTML, /data-builder-session-id="a"/);
  const saving = deferred();
  h.state.bridge.archive_builder_chat = () => saving.promise;
  await h.openBuilderChat('a');
  const archived = h.setBuilderArchived('a', true);
  assert.equal(h.node('send-btn').disabled, true);
  await h.openBuilderChat('b');
  saving.resolve({ display_name: 'Builder a', session: { ...h.state.builderChats[0].session, status: 'stopped' } });
  await archived;
  assert.equal(h.state.activeSessionId, 'b');
  assert.equal(h.node('send-btn').disabled, false);
});

test('Home archives a campaign through its existing owner lifecycle and filters its Interview', async () => {
  const h = harness();
  h.state.campaigns = [{ campaign_id: 'campaign', display_name: 'Synthetic draft', revision: 4,
    lifecycle: 'active', availability: 'draft', sessions: [
      { session_id: 'interview', role: 'builder', status: 'active' }] }];
  const commands = [];
  h.state.bridge.archive_campaign = async (...args) => {
    commands.push(args); h.state.campaigns[0].lifecycle = 'archived';
    h.state.campaigns[0].sessions[0].status = 'stopped';
  };
  h.state.bridge.restore_archived_campaign = async (...args) => {
    commands.push(args); h.state.campaigns[0].lifecycle = 'active';
    h.state.campaigns[0].sessions[0].status = 'active';
  };
  h.renderHome(); h.renderBuilderChatRail();
  assert.match(h.node('campaign-shelves').innerHTML, /data-archive-campaign="campaign"/);
  await h.setCampaignArchived('campaign', true);
  assert.deepEqual(commands[0].slice(1), ['campaign', 4, 'interview']);
  assert.match(h.node('home-campaign-count').textContent, /0 ongoing/);
  assert.doesNotMatch(h.node('builder-chat-rail').innerHTML, /data-builder-session-id="interview"/);
  assert.match(h.node('archived-items-list').innerHTML, /data-restore-campaign="campaign"/);
  assert.match(h.node('builder-chat-rail').innerHTML, /data-builder-session-id="a"/);
  await h.setCampaignArchived('campaign', false);
  assert.match(h.node('builder-chat-rail').innerHTML, /data-builder-session-id="interview"/);
  assert.match(h.node('home-campaign-count').textContent, /1 ongoing/);
});

test('a stopped campaign with a question open is archived, a playing one says to stop first', async () => {
  const h = harness();
  const [chat] = [{ session_id: 'gm', role: 'dm', status: 'active' }];
  h.state.campaigns = [{ campaign_id: 'campaign', display_name: 'Synthetic', revision: 4,
    lifecycle: 'active', availability: 'ready', turn_status: 'open', sessions: [chat] }];
  Object.assign(h.state, { activeCampaignId: 'campaign', activeSessionId: 'gm',
    activeSnapshot: { campaign_id: 'campaign', revision: 4 } });
  const asked = [];
  h.state.bridge.archive_campaign = async (...args) => { asked.push(args.slice(1)); throw new Error('Still saving'); };
  await h.archiveSelectedCampaign();
  assert.deepEqual(asked, []);
  assert.match(h.node('campaign-management-status').textContent, /Press Stop Session first, then Archive/);
  chat.status = 'stopped';
  await h.archiveSelectedCampaign();
  assert.equal(asked.length, 1);
  assert.match(h.node('campaign-management-status').textContent, /The campaign was not archived: Still saving/);
  await h.setCampaignArchived('campaign', true);
  assert.match(h.node('archive-action-status').textContent, /“Synthetic” was not archived.*: Still saving/);
});

test('reasoning picker shows owner defaults and saves the effort for this chat only', async () => {
  const context = reasoningContext();
  const h = await reasoningHarness(context);
  assert.match(h.node('chat-reasoning-btn').title, /X-High \(mode default\)/);
  assert.match(h.node('chat-reasoning-current').innerHTML, /value="max"/);
  assert.doesNotMatch(h.node('chat-reasoning-current').innerHTML, /value="medium"/);
  const commands = [];
  h.state.bridge.switch_session_reasoning = async (command) => {
    commands.push(command);
    const state = context.reasoning_state;
    state[command.mode] = command.effort;
    state.scope = state.once ? 'once' : state.current ? 'session' : 'mode_default';
    state.effective_request = state.once === 'mode_default' ? 'xhigh' : state.once || state.current || 'xhigh';
    return { reasoning_state: { ...state } };
  };
  h.wireControls();
  h.node('chat-reasoning-current').value = 'low';
  h.node('chat-reasoning-current').dispatchEvent({ type: 'change' });
  await h.flush();
  assert.equal(commands[0].mode, 'current');
  assert.equal(commands[0].effort, 'low');
  assert.match(h.node('chat-reasoning-btn').title, /Low \(this chat\)/);
  assert.equal(commands.length, 1, 'only the chat setting is saved');
  await h.showHome();
  assert.equal(h.node('chat-reasoning-btn').disabled, true);
  await h.openBuilderChat('a');
  assert.match(h.node('chat-reasoning-btn').title, /Low \(this chat\)/);
  assert.equal(h.calls.submissions.length, 0);
});

test('reasoning controls use the next model capabilities and report unknown support honestly', async () => {
  const context = reasoningContext({ supported: null, effective_request: null,
    model_id: 'unknown', scope: 'once', once: 'provider_default' });
  context.model_state.once = { provider_id: 'test', model_id: 'unknown' };
  const h = await reasoningHarness(context);
  assert.match(h.node('chat-reasoning-btn').textContent, /Provider default · next reply/);
  assert.match(h.node('chat-reasoning-hint').textContent, /unknown/);
  assert.match(h.node('chat-reasoning-current').innerHTML, /value="xhigh"/);
  context.reasoning_state = { ...context.reasoning_state, current: 'ultra', once: 'ultra', valid: false };
  await h.renderBuilderSession('a');
  assert.match(h.node('chat-reasoning-btn').textContent, /Choose a supported level/);
  assert.match(h.node('chat-reasoning-current').innerHTML, /unavailable/);
  assert.equal(h.node('chat-reasoning-current').disabled, false, 'invalid values must remain resettable');
});

test('GM reasoning displays its own High default and refreshes a consumed next-reply selection', async () => {
  const h = await reasoningHarness();
  configureGM(h);
  const context = reasoningContext({ effective_request: 'high' });
  h.state.bridge.session_context = async () => context;
  await h.openCampaign('campaign', 'gm');
  assert.match(h.node('chat-reasoning-btn').title, /High \(mode default\)/);
  assert.match(h.node('chat-reasoning-current').innerHTML, /Mode default \(High\)/);
  context.reasoning_state = { ...context.reasoning_state, once: 'low', scope: 'once', effective_request: 'low' };
  await h.renderDMSession('campaign', 'gm');
  assert.match(h.node('chat-reasoning-btn').textContent, /Low · next reply/);
  context.reasoning_state = { ...context.reasoning_state, once: null, scope: 'mode_default', effective_request: 'high' };
  await h.renderDMSession('campaign', 'gm');
  assert.match(h.node('chat-reasoning-btn').title, /High \(mode default\)/);
});

test('reasoning changes are disabled during pending replies and stale saves do not affect another chat', async () => {
  const h = await reasoningHarness();
  const saving = deferred();
  let calls = 0;
  h.state.bridge.switch_session_reasoning = async () => { calls++; return saving.promise; };
  const save = h.switchSessionReasoning('current', 'low');
  assert.equal(h.node('chat-reasoning-btn').disabled, true);
  assert.equal(h.node('chat-model-picker-btn').disabled, true);
  await h.openBuilderChat('b');
  saving.resolve({ reasoning_state: reasoningContext({ effective_request: 'low' }).reasoning_state });
  await save;
  assert.match(h.node('chat-reasoning-btn').textContent, /X-High/);
  h.node('player-input').value = 'Synthetic input';
  const sending = h.submitInput('Synthetic input');
  await h.flush();
  assert.equal(h.node('chat-reasoning-btn').disabled, true);
  await h.switchSessionReasoning('current', 'high');
  assert.equal(calls, 1);
  for (const pending of h.pending.values()) pending.resolve({});
  await sending;
});

test('reasoning save failures retain the actual choice and display a safe reset instruction', async () => {
  const h = await reasoningHarness();
  h.state.bridge.switch_session_reasoning = async () => { throw Error('PRIVATE_CREDENTIAL'); };
  await h.switchSessionReasoning('current', 'low');
  assert.match(h.node('chat-reasoning-btn').textContent, /X-High/);
  assert.match(h.node('chat-reasoning-hint').textContent, /Mode default/);
  assert.doesNotMatch(h.node('chat-reasoning-hint').textContent, /PRIVATE_CREDENTIAL/);
});

test('an unsupported model switch keeps the owner model and explains how to reset effort', async () => {
  const h = await reasoningHarness();
  h.state.modelChoices.push({ provider_id: 'test', model_id: 'other', model_name: 'Other' });
  h.node('model-choice').value = h.node('chat-model-choice').value = '1';
  h.state.bridge.switch_session_model = async () => { throw Error('PRIVATE_ERROR'); };
  await h.switchSelectedSessionModel('current');
  assert.equal(h.node('chat-model-choice').value, '0');
  assert.equal(h.node('model-choice').value, '1', 'chat switching must not edit the Settings default selector');
  assert.match(h.node('chat-model-hint').textContent, /Mode default/);
  assert.doesNotMatch(h.node('chat-model-hint').textContent, /PRIVATE_ERROR/);
});

test('connection save identifies invalid nonempty limits before calling the bridge', async () => {
  const h = harness();
  h.node('provider-model-id').value = 'synthetic-model';
  let calls = 0;
  h.state.bridge.save_provider_settings = async () => { calls++; };
  for (const [id, label] of [
    ['provider-context-window', /context token limit/i],
    ['provider-output-limit', /output token limit/i],
    ['provider-builder-output-limit', /Builder output token limit/i],
  ]) {
    for (const value of ['0', '-1', '1.5', 'invalid']) {
      h.node(id).value = value;
      await h.saveSelectedProvider();
      assert.match(h.node('provider-settings-status').textContent, label);
      assert.equal(h.node(id).getAttribute('aria-invalid'), 'true');
      assert.equal(h.node(id).focused, true);
      assert.match(h.node(id).validationMessage, label);
      assert.ok(h.node(id).validityReports > 0);
      assert.equal(h.node('provider-model-advanced').open, true);
    }
    h.node(id).value = '';
  }
  assert.equal(calls, 0);
});

test('connection save preserves blank automatic limits for the owner to resolve', async () => {
  const h = harness();
  h.node('provider-model-id').value = 'synthetic-model';
  let saved;
  h.state.bridge.save_provider_settings = async command => {
    saved = command;
    throw Error('synthetic boundary after command capture');
  };
  await h.saveSelectedProvider();
  assert.equal(saved.configured_context_window, null);
  assert.equal(saved.max_output_tokens, null);
  assert.equal(saved.builder_output_tokens, null);
  for (const id of ['provider-context-window', 'provider-output-limit', 'provider-builder-output-limit']) {
    assert.notEqual(h.node(id).getAttribute('aria-invalid'), 'true');
    assert.equal(h.node(id).validationMessage, '');
  }
});

test('connection save keeps arbitrary bridge failures private', async () => {
  const h = harness();
  h.node('provider-model-id').value = 'synthetic-model';
  h.node('provider-output-limit').value = '32000';
  h.state.providerCapacity = { effective: 64000 };
  h.state.bridge.save_provider_settings = async () => { throw Error('PRIVATE_CREDENTIAL'); };
  await h.saveSelectedProvider();
  assert.doesNotMatch(h.node('provider-settings-status').textContent, /PRIVATE_CREDENTIAL/);
  assert.match(h.node('provider-settings-status').textContent, /Could not save/);
  assert.equal(h.node('provider-output-limit').getAttribute('aria-invalid'), undefined);
});

test('Thinking export requires a fresh explicit opt-in for each export', async () => {
  const h = harness();
  h.state.activeCampaignId = 'selected';
  const calls = [];
  h.state.bridge.export_campaign_file = async (...args) => {
    calls.push(args);
    return { status: 'cancelled' };
  };
  await h.exportSelectedCampaign();
  h.node('export-include-thinking').checked = true;
  await h.exportSelectedCampaign();
  assert.equal(h.node('export-include-thinking').checked, false);
  await h.exportSelectedCampaign();
  assert.deepEqual(calls.map((args) => args[3]), [false, true, false]);
  assert(calls.every((args) => args[2] === 'selected'));
});

test('Home, campaign and Builder navigation keep Builder sessions in the one rail without stopping work', async () => {
  // The expandable rail replaced the old left sidebar; its campaign/status/writer block is gone.
  const h = harness(new Map(), { shippedDom: true });
  configureGM(h);
  assert.equal(h.node('session-context'), null);
  assert.equal(h.node('ctx-writer'), null);
  h.showHome();
  assert.equal(h.node('builder-launcher').hidden, false);
  await h.openCampaign('campaign', 'gm');
  assert.equal(h.node('builder-launcher').hidden, false, 'Builder sessions stay reachable during play');
  assert.equal(h.node('lifecycle-actions').hidden, true, 'active GM needs no right-side session controls');
  await h.openBuilderChat('a');
  assert.equal(h.node('builder-launcher').hidden, false);
  h.showHome();
  assert.equal(h.node('builder-launcher').hidden, false);
  assert.equal(h.calls.stop.length, 0);
  assert.equal(h.calls.submissions.length, 0);
});

test('sidebar toggles are independent and persist through navigation and app reload', async () => {
  const h = harness();
  configureGM(h);
  h.wireControls();
  assert.equal(h.state.sidebarCollapsed.left, true, 'the left rail starts thin');
  h.node('toggle-left-sidebar-btn').dispatchEvent({ type: 'click' });
  assert.equal(h.node('toggle-left-sidebar-btn').getAttribute('aria-expanded'), 'true');
  assert.equal(h.node('toggle-right-sidebar-btn').getAttribute('aria-expanded'), 'true');
  await h.openCampaign('campaign', 'gm');
  h.savePanelLayout({ sidebar_width: 350 });
  await h.flush();
  h.node('toggle-right-sidebar-btn').dispatchEvent({ type: 'click' });
  h.node('home-btn').dispatchEvent({ type: 'click' });
  assert.equal(h.state.view, 'home');
  await h.openCampaign('campaign', 'gm');
  assert.equal(h.node('session-frame').classList.contains('left-sidebar-collapsed'), false);
  assert.equal(h.node('session-frame').classList.contains('right-sidebar-collapsed'), true);
  assert.equal(h.node('right-sidebar').style.width, '350px');
  const reopened = harness(h.storage);
  reopened.initSidebarResize();
  assert.equal(reopened.node('toggle-left-sidebar-btn').getAttribute('aria-label'), 'Hide sessions sidebar');
  assert.equal(reopened.node('toggle-right-sidebar-btn').getAttribute('aria-expanded'), 'false');
  h.node('toggle-right-sidebar-btn').dispatchEvent({ type: 'click' });
  assert.equal(h.node('right-sidebar').style.width, '350px');
  assert.equal(h.node('session-frame').classList.contains('left-sidebar-collapsed'), false);
  assert.equal(h.node('session-frame').classList.contains('right-sidebar-collapsed'), false);
});

test('Audit enables and copies visible records without confirmation and handles save cancellation', async () => {
  const h = harness();
  h.window.confirm = () => { throw Error('Audit must not ask for confirmation'); };
  let enabled = false;
  h.state.bridge.set_admin_full_audit = async (value) => { enabled = value; };
  h.state.bridge.admin_full_audit_status = async () => ({ enabled, trace_count: enabled ? 2 : 0 });
  h.state.bridge.admin_full_audit_record = async (index) => ({ trace: { kind: index ? 'skip' : 'selected', text: 'synthetic' } });
  await h.toggleAdminAudit();
  assert.equal(h.state.adminAuditEnabled, true);
  h.node('admin-audit-search').value = 'selected';
  await h.copyVisibleAdminAudit();
  assert.deepEqual(JSON.parse(h.clipboard[0]), [{ kind: 'selected', text: 'synthetic' }]);
  let exports = 0;
  h.state.bridge.export_admin_audit_file = async () => { exports++; return { status: 'cancelled' }; };
  await h.exportAdminAudit();
  assert.equal(exports, 1);
  assert.equal(h.node('admin-audit-status').textContent, 'Model log export cancelled.');
  assert.equal(h.state.adminAuditTraces.length, 2);
});

test('custom model selection retains its connection API format', () => {
  for (const transport of ['anthropic_messages', 'responses']) {
    const h = harness();
    h.node('provider-preset').value = 'custom';
    h.node('provider-transport').value = transport;
    h.node('provider-discovered-models').value = '0';
    h.state.providerDiscovery = { models: [{ id: 'local', transport: 'chat_completions' }] };
    h.selectDiscoveredProviderModel();
    assert.equal(h.node('provider-transport').value, transport);
    assert.equal(h.node('provider-model-id').value, 'local');
  }
  const h = harness();
  h.node('provider-preset').value = 'opencode-go';
  h.node('provider-transport').value = 'chat_completions';
  h.node('provider-discovered-models').value = '0';
  h.state.providerDiscovery = { models: [{ id: 'named', transport: 'anthropic_messages' }] };
  h.selectDiscoveredProviderModel();
  assert.equal(h.node('provider-transport').value, 'anthropic_messages');
});

test('audit refresh bounds loaded records and coalesces overlapping refreshes', async () => {
  const h = harness();
  const gate = deferred();
  const loaded = [];
  let statuses = 0;
  h.state.bridge.admin_full_audit_status = async () => {
    statuses++;
    await gate.promise;
    return { enabled: true, trace_count: 8973 };
  };
  h.state.bridge.admin_full_audit_record = async (index) => {
    loaded.push(index);
    return { trace: { kind: 'test', index } };
  };
  const first = h.refreshAdminAudit();
  const second = h.refreshAdminAudit();
  gate.resolve();
  await Promise.all([first, second]);
  assert.equal(statuses, 1);
  assert.equal(loaded.length, 50);
  assert.equal(loaded[0], 8923);
  assert.equal(loaded.at(-1), 8972);
  assert.equal(h.state.adminAuditRawTraceCount, 8973);
  assert.equal(h.state.adminAuditTraces.length, 50);
  assert.match(h.node('admin-audit-status').textContent, /latest 50/);
});

test('audit export shows actionable save errors and permits another Save As', async () => {
  const h = harness();
  h.state.adminAuditRawTraceCount = 1;
  let calls = 0;
  h.state.bridge.export_admin_audit_file = async () => {
    calls++;
    throw 'command_rejected: Audit export could not be saved: not enough space. Free space or choose another drive.';
  };
  await h.exportAdminAudit();
  assert.match(h.node('admin-audit-status').textContent, /not enough space/);
  assert.doesNotMatch(h.node('admin-audit-status').textContent, /command_rejected/);
  assert.match(h.node('admin-audit-status').textContent, /choose another drive/);
  assert.equal(h.state.adminAuditRawTraceCount, 1);
  h.state.bridge.export_admin_audit_file = async () => {
    calls++;
    return { status: 'exported', file_name: 'audit.json' };
  };
  await h.exportAdminAudit();
  assert.match(h.node('admin-audit-status').textContent, /Model logs exported as audit.json/);
  assert.equal(calls, 2);
  assert.equal(h.state.adminAuditRawTraceCount, 1);
  assert.equal(h.calls.submissions.length, 0);
});

test('the ChatGPT account page shows a refusal without the desktop host code', async () => {
  const h = harness();
  h.state.bridge.chatgpt_connection = async () => {
    throw 'command_rejected: Install the Codex runtime before connecting ChatGPT.';
  };
  h.showSettingsTab('accounts');
  await h.flush();
  assert.equal(h.node('chatgpt-connection-status').textContent,
    'Install the Codex runtime before connecting ChatGPT.');
});

test('account sign-in polls pending consent and stops after connection or leaving the page', async () => {
  const h = harness();
  let signedIn = false;
  const calls = [];
  h.state.bridge.chatgpt_connection = async (action) => {
    calls.push(action);
    return action === 'models' ? { signed_in: true, models: [
      { id: 'sol', name: 'Sol' }, { id: 'other', name: 'Another model' },
    ] } : { signed_in: signedIn, login_pending: !signedIn };
  };
  h.showSettingsTab('accounts');
  await h.flush();
  assert.match(h.node('chatgpt-connection-status').textContent, /update automatically/);
  const timer = [...h.timers.values()].find((item) => item.ms === 1500);
  assert.ok(timer);
  signedIn = true;
  timer.fn();
  // The poll keeps the one waiting instruction on screen instead of flashing "Connecting…".
  assert.match(h.node('chatgpt-connection-status').textContent, /update automatically/);
  await h.flush();
  assert.deepEqual(calls, ['status', 'status', 'models']);
  assert.equal(h.node('chatgpt-model-card').hidden, false);
  assert.match(h.node('chatgpt-model-choice').innerHTML, /Another model/);
  assert.equal(h.timers.size, 0);
  signedIn = false;
  await h.updateChatGPTConnection('login');
  assert.equal(h.timers.size, 1);
  h.showSettingsTab('models');
  assert.equal(h.timers.size, 0);
});

test('subscription capacities follow the selected saved model and remain blank for an unknown model', () => {
  const h = harness();
  h.state.providerSettings = { configured: [{ preset_id: 'chatgpt_subscription', models: [
    { id: 'sol', configured_context_window: 262144, max_output_tokens: 128000 },
  ] }] };
  h.node('chatgpt-model-choice').value = 'sol';
  h.selectChatGPTModel();
  assert.equal(h.node('chatgpt-model-context').value, 262144);
  h.node('chatgpt-model-choice').value = 'unknown-model';
  h.selectChatGPTModel();
  assert.equal(h.node('chatgpt-model-context').value, '');
  assert.equal(h.node('chatgpt-model-output').value, '');
});

for (const navigateAway of [false, true]) {
  test(`publication refreshes the saved Builder title (navigate away: ${navigateAway})`, async () => {
    const h = harness();
    await h.openBuilderChat('a');
    const publishing = h.submitInput('Validate and publish my setting.');
    const command = h.calls.submissions.at(-1);
    if (navigateAway) await h.openBuilderChat('b');
    h.state.bridge.builder_chat_index = async () => h.state.builderChats.map((chat) =>
      chat.session.session_id === 'a' ? { ...chat, display_name: 'Lantern Harbor · Campaign Setting' } : chat);
    h.pending.get(command.attempt_id).resolve({ status: 'completed' });
    await publishing;
    assert.equal(h.node('session-title').textContent,
      navigateAway ? 'Builder b' : 'Lantern Harbor · Campaign Setting');
    assert.match(h.node('builder-chat-rail').innerHTML, /Lantern Harbor/);
    await h.openBuilderChat('a');
    assert.equal(h.node('session-title').textContent, 'Lantern Harbor · Campaign Setting');
  });
}

for (const message of [
  'The selected provider could not complete the request',
  'The selected model is at capacity. Saved work is kept. Try again later or choose another model for this chat.',
]) test(`a provider rejection stays visible after repaint: ${message}`, async () => {
  const h = harness();
  await h.openBuilderChat('a');
  const failed = h.submitInput('', { builderStart: true, builderSessionId: 'a' });
  const command = h.calls.submissions.at(-1);
  h.state.bridge.session_context = async () => ({ messages: [], activity: {
    attempt_id: command.attempt_id, status: 'interrupted',
  } });
  h.pending.get(command.attempt_id).reject(new Error(message));
  await failed;
  assert.ok(h.node('session-status-text').textContent.includes(message));
  await h.openBuilderChat('b');
  await h.openBuilderChat('a');
  assert.ok(h.node('session-status-text').textContent.includes(message));
});

test('saved Builder questions render their choices and one answer submission', async () => {
  const h = harness();
  h.state.bridge.session_context = async () => ({ messages: [
    {
      message_id: 'malformed-question', kind: 'evidence', content: {
        tool_name: 'ask_question', tool_call_id: 'malformed-call', result: null,
      },
    },
    {
      message_id: 'complete-widget', kind: 'evidence', content: {
        tool_name: 'ask_question', tool_call_id: 'complete-call', result: {
          success: true, status: 'completed', widget: { type: 'complete', data: {} },
        },
      },
    },
    {
      message_id: 'source-question', kind: 'evidence', content: {
        tool_name: 'ask_question', tool_call_id: 'source-call', result: {
          success: true, status: 'awaiting_answer', widget: { type: 'select', data: {
            id: 'companion_source',
            question: 'How should <source> & origin be chosen?',
            options: [
              { value: 'Fully custom', label: 'Fully custom — design from scratch' },
              { value: 'Existing', label: 'Use an existing Companion' },
            ],
          } },
        },
      },
    },
    {
      message_id: 'role-question', kind: 'evidence', content: {
        tool_name: 'ask_question', tool_call_id: 'role-call', result: {
          success: true, status: 'awaiting_answer', widget: { type: 'select', data: {
            id: 'companion_role', question: 'What role should they fill?',
            options: ['Guardian', 'Guide & scout'],
          } },
        },
      },
    },
  ] });

  await h.openBuilderChat('a');
  const html = h.node('chronology').dataset.chronologyHtml;
  assert.match(html, /How should &lt;source&gt; &amp; origin be chosen\?/);
  assert.match(html, /Fully custom — design from scratch/);
  assert.match(html, /Guide &amp; scout/);
  assert.equal((html.match(/data-builder-question-control/g) || []).length, 4);
  assert.equal((html.match(/Submit answers/g) || []).length, 1);
  assert.doesNotMatch(html, /Operation completed/);
  assert.doesNotMatch(html, /The result was saved/);
});

test('Builder question answers use the original saved session and remain readable after reopen', async () => {
  const h = harness();
  const questionMessages = [
    {
      message_id: 'details-question', kind: 'evidence', content: {
        tool_name: 'ask_question', tool_call_id: 'details-call', result: {
          success: true, status: 'awaiting_answer', widget: { type: 'text', data: {
            id: 'companion_details', question: 'What details should be included?',
          } },
        },
      },
    },
    {
      message_id: 'confirm-question', kind: 'evidence', content: {
        tool_name: 'ask_question', tool_call_id: 'confirm-call', result: {
          success: true, status: 'awaiting_answer', widget: { type: 'confirm', data: {
            id: 'include_history', question: 'Include their prior history?',
            options: ['Keep the boundary', 'Change it'],
          } },
        },
      },
    },
  ];
  let savedReply = null;
  h.state.bridge.session_context = async (sessionId) => ({
    messages: sessionId === 'a'
      ? [...questionMessages, ...(savedReply ? [{
          message_id: 'saved-reply', kind: 'user', content: { text: savedReply },
        }] : [])]
      : [{ message_id: 'b-talk', kind: 'talk', content: { text: 'Builder b' } }],
  });
  await h.openBuilderChat('a');
  assert.ok(h.wireBuilderQuestionForms);
  assert.match(h.node('chronology').dataset.chronologyHtml, /Keep the boundary/);
  assert.match(h.node('chronology').dataset.chronologyHtml, /Change it/);

  const textControl = h.makeElement();
  textControl.dataset = {
    builderQuestionKey: 'details-question', builderQuestionType: 'text',
    builderQuestionText: 'What details should be included?', builderQuestionOrder: '0',
  };
  textControl.value = 'A quiet <watcher>';
  textControl.setAttribute('form', 'builder-question-form-a');
  const confirmControl = h.makeElement();
  confirmControl.dataset = {
    builderQuestionKey: 'confirm-question', builderQuestionType: 'confirm',
    builderQuestionText: 'Include their prior history?', builderQuestionOrder: '1',
  };
  confirmControl.value = 'Keep the boundary';
  confirmControl.setAttribute('form', 'builder-question-form-a');
  const submitButton = h.makeElement();
  const form = h.makeElement();
  form.id = 'builder-question-form-a';
  form.dataset = { builderQuestionSession: 'a' };
  form.querySelector = () => submitButton;
  const container = h.makeElement();
  container.querySelectorAll = (selector) => selector === '[data-builder-question-form]'
    ? [form] : [textControl, confirmControl];
  h.wireBuilderQuestionForms(container);

  textControl.dispatchEvent({ type: 'input' });
  confirmControl.dispatchEvent({ type: 'change' });
  await h.openBuilderChat('b');
  form.dispatchEvent({ type: 'submit', preventDefault() {} });
  assert.equal(h.calls.submissions.length, 0);
  await h.openBuilderChat('a');
  let html = h.node('chronology').dataset.chronologyHtml;
  assert.doesNotMatch(html, /A quiet &lt;watcher&gt;/);
  assert.doesNotMatch(html, /value="Keep the boundary" selected/);

  const restoredTextControl = h.makeElement();
  restoredTextControl.dataset = { ...textControl.dataset };
  restoredTextControl.setAttribute('form', 'builder-question-form-a');
  const restoredConfirmControl = h.makeElement();
  restoredConfirmControl.dataset = { ...confirmControl.dataset };
  restoredConfirmControl.setAttribute('form', 'builder-question-form-a');
  const restoredSubmitButton = h.makeElement();
  const restoredForm = h.makeElement();
  restoredForm.id = 'builder-question-form-a';
  restoredForm.dataset = { builderQuestionSession: 'a' };
  restoredForm.querySelector = () => restoredSubmitButton;
  const restoredContainer = h.makeElement();
  restoredContainer.querySelectorAll = (selector) => selector === '[data-builder-question-form]'
    ? [restoredForm] : [restoredTextControl, restoredConfirmControl];
  h.wireBuilderQuestionForms(restoredContainer);
  assert.equal(restoredTextControl.value, 'A quiet <watcher>');
  assert.equal(restoredConfirmControl.value, 'Keep the boundary');

  restoredForm.dispatchEvent({
    type: 'submit', defaultPrevented: false,
    preventDefault() { this.defaultPrevented = true; },
  });
  restoredForm.dispatchEvent({ type: 'submit', preventDefault() {} });
  await h.flush();
  assert.equal(h.calls.submissions.length, 1);
  assert.equal(h.calls.submissions[0].session_id, 'a');
  assert.equal(h.calls.submissions[0].user_text,
    'Here are my answers:\n\n1. What details should be included?\nAnswer: A quiet <watcher>\n\n' +
    '2. Include their prior history?\nAnswer: Keep the boundary');
  await h.openBuilderChat('b');
  savedReply = h.calls.submissions[0].user_text;
  h.pending.get(h.calls.submissions[0].attempt_id).resolve({ status: 'completed' });
  await h.flush();
  await h.openBuilderChat('a');
  html = h.node('chronology').dataset.chronologyHtml;
  assert.match(html, /What details should be included\?/);
  assert.match(html, /A quiet &lt;watcher&gt;/);
  assert.match(html, /A later reply closed these controls/);
  assert.doesNotMatch(html, /Submit answers/);
});

test('freeform character interview answers stay in the original widget after reopen', async () => {
  const h = harness();
  const question = {
    message_id: 'play-question', sequence: 2, kind: 'evidence', content: {
      kind: 'builder_tool_result', tool_name: 'ask_question', tool_call_id: 'play-call',
      arguments: '{"type":"text","id":"player_concept","question":"Who would you like to play?"}',
      result: { success: true, status: 'awaiting_answer', widget: { type: 'text', data: {
        id: 'player_concept', question: 'Who would you like to play?',
      } } },
    },
  };
  let savedAnswer = null;
  h.state.bridge.session_context = async () => ({ messages: [question, ...(savedAnswer ? [{
    message_id: 'saved-play-answer', sequence: 3, kind: 'user', content: savedAnswer,
  }] : [])] });
  await h.openBuilderChat('a');
  const control = h.makeElement();
  control.dataset = { builderQuestionKey: 'play-question', builderQuestionType: 'text',
    builderQuestionText: 'Who would you like to play?', builderQuestionOrder: '0' };
  control.value = '  A calm courier called Rowan <watcher>.\nKeep this exact line.  ';
  control.setAttribute('form', 'builder-question-form-a');
  const button = h.makeElement();
  const form = h.makeElement();
  form.id = 'builder-question-form-a';
  form.dataset = { builderQuestionSession: 'a' };
  form.querySelector = () => button;
  const container = h.makeElement();
  container.querySelectorAll = selector => selector === '[data-builder-question-form]'
    ? [form] : [control];
  h.wireBuilderQuestionForms(container);
  control.dispatchEvent({ type: 'input' });
  form.dispatchEvent({ type: 'submit', preventDefault() {} });
  await h.flush();
  assert.equal(h.calls.submissions.length, 1);
  const command = h.calls.submissions[0];
  // The owner contract preserves the answer and derives provenance from saved evidence.
  savedAnswer = { text: command.user_text, ...(command.builder_question_answers ? {
    kind: 'builder_question_answer', answers: command.builder_question_answers.map(answer => ({
      ...answer, tool_call_id: 'play-call', widget_id: 'player_concept', type: 'text',
      question: 'Who would you like to play?', label: answer.value,
    })),
  } : {}) };
  h.pending.get(command.attempt_id).resolve({ status: 'completed' });
  await h.flush();
  await h.openBuilderChat('b');
  await h.openBuilderChat('a');
  const html = h.node('chronology').dataset.chronologyHtml;
  const card = html.match(/<fieldset[^>]*builder-question-card[\s\S]*?<\/fieldset>/)?.[0] || '';
  assert.match(card, /Who would you like to play\?/);
  assert.match(card, /A calm courier called Rowan &lt;watcher&gt;\./);
  assert.match(card, /Answered/);
  assert.doesNotMatch(html, /Here are my answers:/);
  assert.doesNotMatch(html, /<div class="story-header">You<\/div>/);
  assert.doesNotMatch(html, /Submit answers/);
  assert.equal(command.builder_question_answers[0].question_message_id, 'play-question');
  assert.equal(command.builder_question_answers[0].value, control.value);
});

test('typed answers survive paging and repeated widget ids while literal chat remains visible', async () => {
  const h = harness();
  const question = (id, sequence) => ({ message_id: id, sequence, kind: 'evidence', content: {
    kind: 'builder_tool_result', tool_name: 'ask_question', tool_call_id: `${id}-call`, result: {
      success: true, status: 'awaiting_answer', widget: { type: 'text', data: {
        id: 'player_concept', question: 'Who would you like to play?',
      } },
    },
  } });
  const snapshot = { question_message_id: 'first-question', tool_call_id: 'first-question-call',
    widget_id: 'player_concept', question: 'Who would you like to play?', type: 'text',
    value: 'Rowan <courier>', label: 'Rowan <courier>', custom: false };
  const answer = { message_id: 'answer', sequence: 3, kind: 'user', content: {
    kind: 'builder_question_answer', text: 'Here are my answers: hidden transport text',
    answers: [snapshot],
  } };
  let messages = [answer, question('new-question', 4)];
  h.state.bridge.session_context = async () => ({ messages, latest_user_sequence: 3 });
  await h.openBuilderChat('a');
  let html = h.node('chronology').dataset.chronologyHtml;
  assert.match(html, /Rowan &lt;courier&gt;/);
  assert.equal((html.match(/Answered/g) || []).length, 1);
  assert.match(html, /Submit answers/);
  assert.doesNotMatch(html, /hidden transport text/);
  messages = [question('first-question', 2), ...messages];
  await h.openBuilderChat('a');
  html = h.node('chronology').dataset.chronologyHtml;
  assert.equal((html.match(/Rowan &lt;courier&gt;/g) || []).length, 1);
  assert.equal((html.match(/Answered/g) || []).length, 1);
  assert.match(html, /Submit answers/);
  messages.push({ message_id: 'plain', sequence: 5, kind: 'user', content: {
    text: 'Here are my answers: this is my actual typed chat.',
  } });
  await h.openBuilderChat('a');
  html = h.node('chronology').dataset.chronologyHtml;
  assert.match(html, /Here are my answers: this is my actual typed chat\./);
  assert.match(html, /<div class="story-header">You<\/div>/);
  // A corrupt or mismatched link must remain visible rather than erase player input.
  answer.content.answers = [{ ...snapshot, tool_call_id: 'wrong-call' }];
  await h.openBuilderChat('a');
  assert.match(h.node('chronology').dataset.chronologyHtml, /hidden transport text/);
});

test('rejected question submission keeps its session draft and ordinary composer text', async () => {
  const h = harness();
  h.state.bridge.session_context = async () => ({ messages: [{ message_id: 'question',
    kind: 'evidence', content: { kind: 'builder_tool_result', tool_name: 'ask_question', result: {
      success: true, status: 'awaiting_answer', widget: { type: 'text', data: {
        id: 'concept', question: 'Who would you like to play?',
      } },
    } },
  }] });
  await h.openBuilderChat('a');
  h.node('player-input').value = 'Separate composer draft';
  const control = h.makeElement();
  control.dataset = { builderQuestionKey: 'question', builderQuestionType: 'text',
    builderQuestionText: 'Who would you like to play?', builderQuestionOrder: '0' };
  control.value = 'Keep Rowan';
  control.setAttribute('form', 'builder-question-form-a');
  const form = h.makeElement();
  form.id = 'builder-question-form-a';
  form.dataset = { builderQuestionSession: 'a' };
  form.querySelector = () => h.makeElement();
  const container = h.makeElement();
  container.querySelectorAll = selector => selector === '[data-builder-question-form]'
    ? [form] : [control];
  h.wireBuilderQuestionForms(container);
  control.dispatchEvent({ type: 'input' });
  form.dispatchEvent({ type: 'submit', preventDefault() {} });
  await h.flush();
  const command = h.calls.submissions[0];
  assert.equal(h.state.sessionActivities.get('a').pendingInput, null);
  h.pending.get(command.attempt_id).reject(new Error('Question is stale'));
  await h.flush();
  assert.equal(h.state.builderQuestionDrafts.get('a').get('question').text, 'Keep Rowan');
  assert.equal(h.node('player-input').value, 'Separate composer draft');
  assert.equal(h.calls.submissions.length, 1);
});

test('paged Builder history loads on scroll, preserves position and ignores a departed page', async () => {
  const h = harness();
  const older = deferred();
  const calls = [];
  const message = (sequence) => ({ sequence, message_id: `saved-${sequence}`,
    kind: 'talk', content: { text: `Saved prose ${sequence}` } });
  h.state.bridge.session_context = async () => { throw new Error('Full history is forbidden'); };
  h.state.bridge.session_history_page = async (id, before) => {
    calls.push([id, before ?? null]);
    if (before != null) return older.promise;
    return { messages: [message(51), message(52)], next_before_sequence: 51,
      latest_sequence: 52, latest_user_sequence: 49 };
  };
  const container = h.node('chronology');
  Object.defineProperty(container, 'scrollHeight', { get() {
    return (container.dataset.chronologyHtml?.match(/story-card talk/g) || []).length * 100;
  } });
  await h.openBuilderChat('a');
  assert.deepEqual(calls, [['a', null]]);
  assert.match(container.dataset.chronologyHtml, /Saved prose 52/);
  assert.doesNotMatch(container.dataset.chronologyHtml, /Saved prose 50/);
  container.scrollTop = 10;
  container.dispatchEvent({ type: 'scroll' });
  container.dispatchEvent({ type: 'scroll' });
  assert.deepEqual(calls, [['a', null], ['a', 51]]);
  older.resolve({ messages: [message(49), message(50)], next_before_sequence: 49 });
  await h.flush();
  assert.match(container.dataset.chronologyHtml, /Saved prose 50/);
  assert.equal(container.scrollTop, 210);
  const late = deferred();
  h.state.bridge.session_history_page = async (id, before) => before != null ? late.promise : {
    messages: [{ ...message(1), content: { text: `Other session ${id}` } }],
    latest_sequence: 1, next_before_sequence: null,
  };
  container.scrollTop = 0;
  container.dispatchEvent({ type: 'scroll' });
  await h.openBuilderChat('b');
  late.resolve({ messages: [message(48)], next_before_sequence: null });
  await h.flush();
  assert.match(container.dataset.chronologyHtml, /Other session b/);
  assert.doesNotMatch(container.dataset.chronologyHtml, /Saved prose 48/);
});

for (const role of ['builder', 'dm']) test(`${role} refreshes replace the older-history handler`, async () => {
  const h = harness();
  if (role === 'dm') configureGM(h);
  const olderButton = element();
  h.node('chronology').querySelector = selector => selector === '[data-load-older]' ? olderButton : null;
  let olderReads = 0;
  h.state.bridge.session_history_page = async (id, before) => {
    if (before != null) olderReads++;
    return { latest_sequence: 80, next_before_sequence: before == null ? 79 : null,
      messages: [{ sequence: before == null ? 79 : 39, message_id: `message-${before ?? 79}`,
        kind: 'user', content: { text: before == null ? 'Recent action' : 'Earlier action' } }] };
  };
  if (role === 'dm') await h.openCampaign('campaign', 'gm');
  else await h.openBuilderChat('a');
  for (let refresh = 0; refresh < 20; refresh++) {
    if (role === 'dm') await h.renderDMSession('campaign', 'gm');
    else await h.renderBuilderSession('a');
  }
  assert.equal(olderButton.listenerCount('click'), 1,
    'unchanged history controls must not retain every prior render and its context');
  olderButton.dispatchEvent({ type: 'click' });
  await h.flush();
  assert.equal(olderReads, 1);
  assert.match(h.node('chronology').dataset.chronologyHtml, /Earlier action/);
  assert.match(h.node('chronology').dataset.chronologyHtml, /Recent action/);
});

test('older messages loaded while the panels were still loading keep their saved details', async () => {
  const h = harness();
  configureGM(h);
  const panels = deferred();
  const saved = (sequence) => ({ sequence, message_id: `message-${sequence}`, kind: 'canonical_reference',
    canonical_sequence: sequence, content: { event_type: 'talk', safe_payload: { text: `Told ${sequence}` } } });
  h.state.bridge.campaign_panels = () => panels.promise;
  h.state.bridge.session_history_page = async (_id, before) => ({ latest_sequence: 80,
    next_before_sequence: before == null ? 79 : null, messages: [saved(before == null ? 79 : 39)] });
  h.state.bridge.player_projection_page = async (_id, after) => [39, 79].filter((sequence) => sequence > after)
    .map((sequence) => ({ kind: 'talk', sequence, attempt_id: `attempt-${sequence}`,
      safe_payload: { text: `Told ${sequence}` } }));
  const container = h.node('chronology');
  const drawn = (sequence) => container.dataset.chronologyHtml.includes(`"narration-attempt-${sequence}-talk"`);
  const opening = h.openCampaign('campaign', 'gm');
  await h.flush();
  assert.ok(drawn(79));
  container.scrollTop = 0;
  container.dispatchEvent({ type: 'scroll' });
  await h.flush();
  assert.ok(drawn(39));
  panels.resolve({ campaign_id: 'campaign', revision: 1, surfaces: [] });
  await opening;
  assert.ok(drawn(39) && drawn(79));
});

test('one press on Load older messages brings back several replies, however much each one saved', async () => {
  const h = harness();
  configureGM(h);
  const olderButton = element();
  h.node('chronology').querySelector = selector => selector === '[data-load-older]' ? olderButton : null;
  // Sixty turns: the player's line, then 40 saved messages of the Game Master's work.
  const saved = Array.from({ length: 60 * 41 }, (_, index) => ({ sequence: index + 1, message_id: `m-${index + 1}`,
    ...(index % 41 === 0 ? { kind: 'user', content: { text: `Turn ${index / 41 + 1}.` } }
      : { kind: 'evidence', content: { kind: 'gm_system_contract' } }) }));
  const reads = [];
  h.state.bridge.session_history_page = async (id, before = null, limit = 50) => {
    if (before != null) reads.push(limit);
    const earlier = saved.filter((m) => before == null || m.sequence < before);
    const messages = earlier.slice(-limit);
    return { latest_sequence: saved.length, messages,
      next_before_sequence: messages.length < earlier.length ? messages[0].sequence : null };
  };
  await h.openCampaign('campaign', 'gm');
  const shown = () => (h.node('chronology').dataset.chronologyHtml.match(/Turn \d+\./g) || []).map((turn) => Number(turn.match(/\d+/)[0]));
  assert.ok(shown().length <= 2, 'the newest page holds a turn or two');
  let presses = 0;
  while (shown()[0] !== 1) {
    const before = shown().length;
    olderButton.dispatchEvent({ type: 'click' });
    await h.flush();
    presses += 1;
    assert.ok(shown()[0] === 1 || shown().length - before >= 10, `press ${presses} brought ${shown().length - before} turns`);
    assert.ok(presses <= 6, 'the start of an hour-long campaign is a few presses away');
  }
  assert.deepEqual(shown(), Array.from({ length: 60 }, (_, index) => index + 1), 'every turn once, in order');
  assert.ok(reads.every((limit) => limit <= 200), 'the owner answers at most 200 messages a read');
});

test('paged refresh fills a gap without dropping already loaded messages', async () => {
  const h = harness();
  let refreshed = false;
  const calls = [];
  const page = (sequences, cursor) => ({ messages: sequences.map((sequence) => ({ sequence,
    message_id: `m-${sequence}`, kind: 'talk', content: { text: `Line ${sequence}` } })),
    next_before_sequence: cursor, latest_sequence: refreshed ? 8 : 2 });
  h.state.bridge.session_history_page = async (id, before) => {
    calls.push(before ?? null);
    if (!refreshed) return page([1, 2], null);
    if (before === 7) return page([5, 6], 5);
    if (before === 5) return page([3, 4], 3);
    return page([7, 8], 7);
  };
  await h.openBuilderChat('a');
  refreshed = true;
  await h.renderBuilderSession('a');
  assert.deepEqual(calls, [null, null, 7, 5]);
  assert.deepEqual(Array.from(h.state.displayHistory.context.messages, (m) => m.sequence),
    [1, 2, 3, 4, 5, 6, 7, 8]);
});

test('a paged question stays closed when the later user answer is outside its page', async () => {
  const h = harness();
  h.state.bridge.session_history_page = async () => ({ latest_sequence: 80,
    latest_user_sequence: 70, next_before_sequence: 60, messages: [{
      sequence: 60, message_id: 'old-question', kind: 'evidence', content: {
        tool_name: 'ask_question', result: { success: true, status: 'awaiting_answer',
          widget: { type: 'select', data: {
            id: 'old', question: 'An answered question?', options: ['Yes'],
          } } },
      },
    }] });
  await h.openBuilderChat('a');
  assert.match(h.node('chronology').dataset.chronologyHtml, /A later reply closed these controls/);
  assert.doesNotMatch(h.node('chronology').dataset.chronologyHtml, /Submit answers/);
});

for (const straddling of [true, false]) test(`paged reopen includes the complete ${straddling ? 'straddling' : 'offpage'} question group`, async () => {
  const h = harness();
  const question = (id, sequence, text) => ({ message_id: id, sequence, kind: 'evidence', content: {
    kind: 'builder_tool_result', tool_name: 'ask_question', tool_call_id: `${id}-call`, result: {
      success: true, status: 'awaiting_answer', widget: { type: 'text', data: { id, question: text } },
    },
  } });
  const questions = [question('early', 2, 'Who would you like to play?'),
    question('background', straddling ? 103 : 3, 'What is their background?')];
  const page = { latest_sequence: 103, latest_user_sequence: 1, next_before_sequence: 54,
    messages: Array.from({ length: 50 }, (_, index) => ({ sequence: 54 + index,
      message_id: `progress-${index}`, kind: 'talk', content: { text: 'Builder progress' } })),
    builder_question_messages: questions };
  if (straddling) page.messages[49] = questions[1];
  const reads = [];
  h.state.bridge.session_context = async () => { throw new Error('Do not read full history'); };
  h.state.bridge.session_history_page = async (sessionId, before) => {
    reads.push([sessionId, before]); return page;
  };
  h.state.builderQuestionDrafts.set('a', new Map([['early', { text: 'Keep Rowan' }]]));
  await h.openBuilderChat('a');
  let html = h.node('chronology').dataset.chronologyHtml;
  assert.match(html, /Who would you like to play\?/);
  assert.match(html, /What is their background\?/);
  assert.equal((html.match(/data-builder-question-type="text"/g) || []).length, 2);
  assert.match(html, /Submit answers/);
  assert.equal(reads.length, 1, 'question projection must not load unrelated history pages');
  await h.openBuilderChat('b');
  await h.openBuilderChat('a');
  html = h.node('chronology').dataset.chronologyHtml;
  assert.equal((html.match(/data-builder-question-type="text"/g) || []).length, 2);
  assert.equal(h.state.builderQuestionDrafts.get('a').get('early').text, 'Keep Rowan');
  assert.equal(h.calls.submissions.length, 0);
  const makeForm = () => {
    const controls = questions.map((question, index) => {
      const control = h.makeElement();
      control.dataset = { builderQuestionKey: question.message_id, builderQuestionType: 'text',
        builderQuestionText: question.content.result.widget.data.question, builderQuestionOrder: `${index}` };
      control.setAttribute('form', 'builder-question-form-a');
      return control;
    });
    const button = h.makeElement(), form = h.makeElement(), container = h.makeElement();
    form.id = 'builder-question-form-a'; form.dataset = { builderQuestionSession: 'a' };
    form.querySelector = () => button;
    container.querySelectorAll = selector => selector === '[data-builder-question-form]' ? [form] : controls;
    h.wireBuilderQuestionForms(container);
    return { controls, form };
  };
  let form = makeForm();
  assert.equal(form.controls[0].value, 'Keep Rowan');
  form.controls[1].value = 'Courier';
  form.controls[1].dispatchEvent({ type: 'input' });
  await h.openBuilderChat('b');
  form.form.dispatchEvent({ type: 'submit', preventDefault() {} });
  assert.equal(h.calls.submissions.length, 0);
  await h.openBuilderChat('a');
  form = makeForm();
  assert.equal(form.controls[1].value, 'Courier');
  form.form.dispatchEvent({ type: 'submit', preventDefault() {} });
  form.form.dispatchEvent({ type: 'submit', preventDefault() {} });
  await h.flush();
  const command = h.calls.submissions[0];
  assert.equal(h.calls.submissions.length, 1);
  assert.equal(command.session_id, 'a');
  assert.deepEqual(Array.from(command.builder_question_answers, answer => answer.question_message_id),
    ['early', 'background']);
  assert.equal(command.builder_question_answers[0].value, 'Keep Rowan');
  h.pending.get(command.attempt_id).reject(new Error('Controlled rejection retains drafts'));
  await h.flush();
  assert.equal(h.state.builderQuestionDrafts.get('a').get('early').text, 'Keep Rowan');
});

test('a closure refresh wins over an older question page still loading', async () => {
  const h = harness();
  const older = deferred();
  const question = { message_id: 'question', sequence: 2, kind: 'evidence', content: {
    kind: 'builder_tool_result', tool_name: 'ask_question', tool_call_id: 'question-call', result: {
      success: true, status: 'awaiting_answer', widget: { type: 'text', data: {
        id: 'concept', question: 'Who would you like to play?',
      } },
    },
  } };
  let closed = false;
  const newest = () => ({ latest_sequence: closed ? 104 : 103, latest_user_sequence: closed ? 104 : 1,
    next_before_sequence: 54, builder_question_messages: closed ? [] : [question],
    messages: closed ? [{ message_id: 'closure', sequence: 104, kind: 'user',
      content: { text: 'I changed my mind' } }] : [{ message_id: 'progress', sequence: 103,
      kind: 'talk', content: { text: 'Builder progress' } }],
  });
  h.state.bridge.session_history_page = async (_id, before) => before == null ? newest() : older.promise;
  h.state.builderQuestionDrafts.set('a', new Map([['question', { text: 'Keep Rowan' }]]));
  await h.openBuilderChat('a');
  h.node('chronology').dispatchEvent({ type: 'scroll' });
  assert.equal(h.state.displayHistory.loadingOlder, true);
  assert.equal(h.state.builderQuestionDrafts.get('a').get('question').text, 'Keep Rowan');
  closed = true;
  await h.renderBuilderSession('a');
  older.resolve({ messages: [question], latest_sequence: 103, latest_user_sequence: 1,
    builder_question_messages: [question], next_before_sequence: null });
  await h.flush();
  const html = h.node('chronology').dataset.chronologyHtml;
  assert.match(html, /I changed my mind/);
  assert.match(html, /A later reply closed these controls/);
  assert.doesNotMatch(html, /Submit answers/);
  assert.equal(h.state.displayHistory.context.latest_user_sequence, 104);
  assert.equal(h.calls.submissions.length, 0);
});

test('a closure observed while filling a refresh gap closes its projected form', async () => {
  const h = harness();
  const gap = deferred();
  let advanced = false;
  const question = { message_id: 'question', sequence: 2, kind: 'evidence', content: {
    kind: 'builder_tool_result', tool_name: 'ask_question', tool_call_id: 'question-call', result: {
      success: true, status: 'awaiting_answer', widget: { type: 'text', data: {
        id: 'concept', question: 'Who would you like to play?',
      } },
    },
  } };
  h.state.bridge.session_history_page = async (_id, before) => {
    if (before != null) return gap.promise;
    if (!advanced) return { messages: [{ message_id: 'user', sequence: 1, kind: 'user',
      content: { text: 'Create a character' } }], latest_sequence: 1, latest_user_sequence: 1,
      builder_question_messages: [], next_before_sequence: null };
    return { messages: [{ message_id: 'progress', sequence: 104, kind: 'talk',
      content: { text: 'Builder progress' } }], latest_sequence: 104, latest_user_sequence: 1,
      builder_question_messages: [question], next_before_sequence: 100 };
  };
  await h.openBuilderChat('a');
  h.state.builderQuestionDrafts.set('a', new Map([['question', { text: 'Keep Rowan' }]]));
  advanced = true;
  const refresh = h.renderBuilderSession('a');
  await h.flush();
  assert.equal(h.state.builderQuestionDrafts.get('a').get('question').text, 'Keep Rowan');
  gap.resolve({ messages: [question], latest_sequence: 105, latest_user_sequence: 105,
    builder_question_messages: [], next_before_sequence: null });
  await refresh;
  assert.doesNotMatch(h.node('chronology').dataset.chronologyHtml, /Submit answers/);
  assert.equal(h.state.displayHistory.context.latest_user_sequence, 105);
  assert.equal(h.calls.submissions.length, 0);
});

test('paged DM history keeps its canonical acknowledgement outside the visible page', async () => {
  const h = harness();
  configureGM(h);
  h.state.bridge.session_history_page = async () => ({ latest_sequence: 80,
    latest_canonical_sequence: 37, next_before_sequence: 79, messages: [{
      sequence: 79, message_id: 'latest-user', kind: 'user', content: { text: 'Next?' },
    }] });
  await h.openCampaign('campaign', 'gm');
  const activity = h.ensureSessionActivity({ sessionId: 'gm', sessionRole: 'dm', campaignId: 'campaign' });
  assert.equal(activity.acknowledgedSequence, 37);
});

test('canonical inventory bookkeeping stays inside current GM activity without a legacy receipt', async () => {
  const h = harness();
  configureGM(h);
  const result = { status: 'committed', tool: 'update_srd_carried_inventory',
    context: { private: 'PRIVATE INVENTORY' }, logs: [], narrative_directives: [] };
  h.state.bridge.session_context = async () => ({ messages: [
    { sequence: 1, message_id: 'input', kind: 'user', content: { text: 'Accept the tent.' } },
    { sequence: 2, message_id: 'inventory', kind: 'canonical_reference', canonical_sequence: 28,
      content: { event_type: 'tool_result', safe_payload: { status: 'committed', result } } },
    { sequence: 3, message_id: 'write', kind: 'evidence', content: {
      kind: 'provider_tool_results', results: [{ tool_call_id: 'write', name: 'update_campaign_file' }],
      activity: { attempt_id: 'a', basis_message_id: 'input', source_order: 2 } } },
    { sequence: 4, message_id: 'done', kind: 'evidence', content: {
      kind: 'gm_turn_activity', attempt_id: 'a', basis_message_id: 'input' } },
  ] });
  h.state.bridge.player_projection = async () => [{ kind: 'tool_card', sequence: 28,
    safe_payload: { status: 'committed', result, tool_name: 'update_srd_carried_inventory',
      routine_activity: 'character_update' } }];
  await h.openCampaign('campaign', 'gm');
  const html = h.node('chronology').dataset.chronologyHtml;
  assert.equal((html.match(/class="agent-activity"/g) || []).length, 1);
  assert.match(html, /Update campaign records/);
  assert.doesNotMatch(html, /Update Srd Carried Inventory|Operation completed|PRIVATE INVENTORY/i);
});

test('reopened package routine receipts group by their saved attempt without leaking private details', async () => {
  for (const correlated of ['evidence', 'page', null]) {
    const h = harness();
    configureGM(h);
    const result = { status: 'committed', activity_label: 'Prepare creature',
      context: { secret: 'PRIVATE CREATURE STATS' } };
    const activity = { attempt_id: 'a', basis_message_id: 'input', source_order: 1 };
    h.state.bridge.session_context = async () => ({ messages: [
      ...(correlated === 'page' ? [] : [
        { sequence: 1, message_id: 'input', kind: 'user', content: { text: 'Continue' } },
      ]),
      { sequence: 2, message_id: 'prepared', kind: 'canonical_reference', canonical_sequence: 28,
        content: { event_type: 'tool_result', safe_payload: { status: 'committed', result },
          ...(correlated === 'page' ? { activity } : {}) } },
      ...(correlated === 'evidence' ? [{ sequence: 3, message_id: 'correlation', kind: 'evidence',
        content: { kind: 'mechanics_activity', action_id: 'prepare',
          activity } }] : []),
      { sequence: 3, message_id: 'provider', kind: 'evidence', content: {
        kind: 'provider_tool_results', activity: { attempt_id: 'a', basis_message_id: 'input' },
        results: [{ name: 'custom_prepare', content: JSON.stringify({ action_id: 'prepare', result }) }],
      } },
    ] });
    h.state.bridge.player_projection = async () => [{ kind: 'tool_card', sequence: 28,
      safe_payload: { status: 'committed', result,
        action_id: 'prepare', tool_name: 'custom_prepare' } }];
    await h.openCampaign('campaign', 'gm');
    const html = h.node('chronology').dataset.chronologyHtml;
    assert.equal((html.match(/Prepare creature/g) || []).length, 1);
    assert.match(html, /GM activity/);
    assert.doesNotMatch(html, /PRIVATE CREATURE STATS|Resolve game action/);
    assert.doesNotMatch(html, /Operation |<summary>Details/); // Correlation is never invented to hide a receipt.
  }
});

test('what a result tells the GM alone is nowhere in the Story', async () => {
  const shown = { version: 1, title: 'The turn is over', summary: [], details: [], actions: [] };
  for (const result_card of [null, shown]) {
    const h = harness();
    configureGM(h);
    const result = { status: 'committed', activity_label: 'End the turn', result_card, logs: [],
      context: { secret: 'PRIVATE LOOKOUT' },
      narrative_directives: [{ text: 'The player does not know: the lookout woke.', style: 'system' }] };
    h.state.bridge.session_context = async () => ({ messages: [
      { sequence: 1, message_id: 'input', kind: 'user', content: { text: 'I end my turn.' } },
      { sequence: 2, message_id: 'ended', kind: 'canonical_reference', canonical_sequence: 28,
        content: { event_type: 'tool_result', safe_payload: { status: 'committed', result } } },
      { sequence: 3, message_id: 'results', kind: 'evidence', content: {
        kind: 'provider_tool_results', activity: { attempt_id: 'a', basis_message_id: 'input' },
        results: [{ name: 'custom_end', content: JSON.stringify({ action_id: 'end', result }) }] } },
    ] });
    h.state.bridge.player_projection = async () => [{ kind: 'tool_card', sequence: 28,
      safe_payload: { status: 'committed', result, action_id: 'end', tool_name: 'custom_end' } }];
    await h.openCampaign('campaign', 'gm');
    const html = h.node('chronology').dataset.chronologyHtml;
    assert.match(html, /I end my turn/);
    if (result_card) assert.match(html, /The turn is over/);
    assert.doesNotMatch(html, /lookout|does not know/i);
  }
});

test('a step that was not carried out speaks only when the player pressed for it, and cards stay', async () => {
  for (const [result, player_action] of [
    [{ status: 'failed' }, true], [{ status: 'rejected' }, true], [{ status: 'committed', success: false }, true],
    [{ status: 'failed' }], [{ status: 'rejected' }], [{ status: 'committed', success: false }],
    [{ status: 'committed', result_card: { version: 1, title: 'Inventory outcome',
      summary: [], details: [], actions: [] } }],
  ]) {
    const h = harness();
    configureGM(h);
    h.state.bridge.session_context = async () => ({ messages: [
      { sequence: 1, message_id: 'inventory', kind: 'canonical_reference', canonical_sequence: 28,
        content: { event_type: 'tool_result', safe_payload: { status: 'committed', result } } },
    ] });
    h.state.bridge.player_projection = async () => [{ kind: 'tool_card', sequence: 28,
      safe_payload: { status: 'committed', result, tool_name: 'update_srd_carried_inventory',
        ...(player_action ? { player_action } : {}), routine_activity: 'character_update' } }];
    await h.openCampaign('campaign', 'gm');
    const html = h.node('chronology').dataset.chronologyHtml;
    assert.doesNotMatch(html, /agent-operation|Operation |<summary>Details/);
    if (result.result_card) {
      assert.match(html, /story-card/);
      assert.match(html, /Inventory outcome/);
    } else if (player_action) {
      assert.match(html, /inline-feedback/);
      assert.match(html, /could not complete|unavailable/);
    } else {
      assert.doesNotMatch(html, /inline-feedback|could not complete|unavailable/);
    }
  }
});

test('an action the player pressed and the rules could not carry out is named by its button, and nothing changed', async () => {
  const press = (label) => ({ sequence: 1, message_id: 'press', kind: 'evidence',
    content: queueSnapshot('failed', [queueStep(label, 'failed', { operation_id: 'pressed-1',
      source: { action_id: 'haul' }, tool: 'haul_the_load' })]) });
  const nothingChanged = 'wasn’t done: the rules couldn’t carry it out. Nothing has changed.';
  for (const [saved, told] of [
    [[press('Haul <all>')], `“Haul &lt;all&gt;” ${nothingChanged}`],
    // Saved without its label, the step has the action's id there
    [[press('haul')], `Your action ${nothingChanged}`],
    [[], `Your action ${nothingChanged}`],
    // The Game Master's own step
    [[], null],
  ]) {
    const h = harness();
    configureGM(h);
    const payload = { status: 'failed', tool_name: 'haul_the_load', action_id: 'pressed-1',
      result: { status: 'failed', code: 'tool_execution_failed', reason: 'PRIVATE DEFECT' } };
    h.state.bridge.session_context = async () => ({ messages: [...saved,
      { sequence: 2, message_id: 'step', kind: 'canonical_reference', canonical_sequence: 28,
        content: { event_type: 'tool_result', safe_payload: payload } },
    ] });
    h.state.bridge.player_projection = async () => [{ kind: 'tool_card', sequence: 28,
      safe_payload: { ...payload, ...(told ? { player_action: true } : {}) } }];
    await h.openCampaign('campaign', 'gm');
    const html = h.node('chronology').dataset.chronologyHtml;
    assert.doesNotMatch(html, /PRIVATE DEFECT|Try again|Haul the load|haul_the_load/);
    if (told) assert.ok(html.includes(told), html);
    else assert.doesNotMatch(html, /inline-feedback|wasn’t done/);
  }
});

test('DM control enrichment follows the loaded history boundary when scrolling back', async () => {
  const h = harness();
  configureGM(h);
  const calls = [];
  const message = (sequence, canonical) => ({ sequence, canonical_sequence: canonical,
    message_id: `reference-${sequence}`, kind: 'canonical_reference',
    content: { event_type: 'talk', safe_payload: { text: `Narration ${sequence}` } } });
  h.state.bridge.player_projection = async () => { throw new Error('Full projection is forbidden'); };
  h.state.bridge.session_history_page = async (id, before) => ({ latest_sequence: 80,
    latest_canonical_sequence: 37, next_before_sequence: before == null ? 79 : null,
    messages: before == null ? [message(79, 37)] : [message(39, 19)] });
  h.state.bridge.player_projection_page = async (id, after) => { calls.push(after); return []; };
  await h.openCampaign('campaign', 'gm');
  assert.deepEqual(calls, [36]);
  h.node('chronology').scrollTop = 0;
  h.node('chronology').dispatchEvent({ type: 'scroll' });
  await h.flush();
  assert.deepEqual(calls, [36, 18]);
  assert.match(h.node('chronology').dataset.chronologyHtml, /Narration 39/);
  assert.match(h.node('chronology').dataset.chronologyHtml, /Narration 79/);
});

// A GM response presents its beats one at a time, and each beat redraws Story. A reader at
// the bottom is kept there as beats arrive. A reader who has scrolled up is not moved: the page
// does not write their position back. The browser scrolls off the page's thread, so a value the page
// read a moment ago is already behind where the reader is; writing it back pulls them up and cuts
// their scroll short.
test('beats arriving while the GM works keep a reader at the bottom and never move one reading back', async () => {
  const h = harness();
  configureGM(h);
  const changes = { epoch: 7, messages: 0, campaign: 0, gated: 0, held: false,
    live: { run: { active: 'a' }, activity_progress: null, context_status_hint: null, provisional: [] } };
  let beats = 0;
  h.state.bridge.session_history_page = async () => ({
    latest_sequence: 1 + beats,
    messages: [
      { sequence: 1, message_id: 'user-1', kind: 'user', content: { text: 'We search the ruins.' } },
      ...Array.from({ length: beats }, (_, index) => ({ sequence: 2 + index, message_id: `beat-${index}`,
        kind: 'canonical_reference', canonical_sequence: 1 + index,
        content: { event_type: 'talk', safe_payload: { text: `Beat ${index} of the search.` } } })),
    ],
  });
  h.state.bridge.player_projection_page = async () => [];
  h.state.bridge.campaign_panels = async () => ({ campaign_id: 'campaign', revision: 1, surfaces: [] });
  h.state.bridge.display_changes = async () => structuredClone(changes);
  // Story's box: 100px a card, 300px tall. `shown` is where the reader is; `scrollTop` is what the
  // page reads, which trails a scroll under way. Every write the page makes moves the reader.
  const story = h.node('chronology');
  const writes = [];
  let shown = 0;
  let read = 0;
  const height = () => (story.dataset.chronologyHtml?.match(/story-card talk/g) || []).length * 100;
  const bottom = () => Math.max(0, height() - 300);
  Object.defineProperty(story, 'clientHeight', { value: 300 });
  Object.defineProperty(story, 'scrollHeight', { get: height });
  Object.defineProperty(story, 'scrollTop', {
    get: () => Math.min(read, bottom()),
    set(value) { writes.push(value); shown = read = Math.max(0, Math.min(value, bottom())); },
  });
  const scrollTo = (value) => { shown = read = value; story.dispatchEvent({ type: 'scroll' }); };
  await h.openCampaign('campaign', 'gm');
  const running = h.submitInput('We search the ruins.');
  await h.flush();
  const activity = h.state.sessionActivities.get('gm');
  const poll = async () => {
    h.timers.get(activity.projectionTimer).fn();
    for (let n = 0; n < 20 && (n === 0 || activity.projectionPollBusy); n++) await h.flush();
    assert.equal(activity.projectionPollBusy, false, 'the poll finished');
  };
  const beat = async () => {
    beats++;
    changes.messages++;
    await poll();
    assert.match(story.dataset.chronologyHtml, new RegExp(`Beat ${beats - 1} of the search`));
  };
  await poll();

  // At the bottom: each beat keeps the newest one in view.
  for (let n = 0; n < 6; n++) await beat();
  assert.equal(shown, bottom(), 'a reader at the bottom follows the beats');
  scrollTo(bottom());

  // Reading back: the reader scrolled up, and is still scrolling when the next beats arrive.
  scrollTo(150);
  shown = 190;
  writes.length = 0;
  await beat();
  await beat();
  assert.deepEqual(writes, [], 'the page writes no reading position back');
  assert.equal(shown, 190, 'a reader reading back is not moved');

  // Back at the bottom, following resumes.
  scrollTo(bottom());
  await beat();
  assert.equal(shown, bottom(), 'following resumes at the bottom');
  h.pending.get(activity.attemptId).resolve({ status: 'completed' });
  await running;
});

test('a later Builder question group does not collect controls superseded by an earlier reply', async () => {
  const h = harness();
  h.state.bridge.session_context = async () => ({ messages: [
    {
      message_id: 'old-question', kind: 'evidence', content: {
        tool_name: 'ask_question', result: {
          success: true, status: 'awaiting_answer', widget: { type: 'select', data: {
            id: 'old', question: 'Old question?', options: ['Old answer'],
          } },
        },
      },
    },
    { message_id: 'old-reply', kind: 'user', content: { text: 'Old answer' } },
    {
      message_id: 'new-question', kind: 'evidence', content: {
        tool_name: 'ask_question', result: {
          success: true, status: 'awaiting_answer', widget: { type: 'select', data: {
            id: 'new', question: 'New question?', options: [
              { value: 'path.navigator', label: 'Navigator' },
              { value: 'path.guardian', label: 'Guardian' },
            ],
          } },
        },
      },
    },
  ] });
  await h.openBuilderChat('a');
  const html = h.node('chronology').dataset.chronologyHtml;
  const oldCard = html.match(/data-chronology-key="old-question"[\s\S]*?<\/fieldset>/)?.[0] || '';
  assert.match(oldCard, /disabled/);
  assert.doesNotMatch(oldCard, /form="builder-question-form-a"/);

  const oldControl = h.makeElement();
  oldControl.dataset = {
    builderQuestionKey: 'old-question', builderQuestionType: 'select',
    builderQuestionText: 'Old question?', builderQuestionOrder: '0',
  };
  const newControl = h.makeElement();
  newControl.dataset = {
    builderQuestionKey: 'new-question', builderQuestionType: 'select',
    builderQuestionText: 'New question?', builderQuestionOrder: '2',
  };
  newControl.selectedOptions = [{ textContent: 'Choose an answer' }];
  newControl.setAttribute('form', 'builder-question-form-a');
  const submitButton = h.makeElement();
  const form = h.makeElement();
  form.id = 'builder-question-form-a';
  form.dataset = { builderQuestionSession: 'a' };
  form.querySelector = () => submitButton;
  const container = h.makeElement();
  container.querySelectorAll = (selector) => selector === '[data-builder-question-form]'
    ? [form] : [oldControl, newControl];
  h.wireBuilderQuestionForms(container);
  form.dispatchEvent({ type: 'submit', preventDefault() {} });
  await h.flush();
  assert.equal(h.calls.submissions.length, 0, 'the placeholder is not a player answer');
  assert.equal(newControl.focused, true);

  newControl.value = 'path.navigator';
  newControl.selectedOptions = [{ textContent: 'Navigator' }];
  form.dispatchEvent({ type: 'submit', preventDefault() {} });
  await h.flush();

  assert.equal(h.calls.submissions.length, 1);
  assert.equal(h.calls.submissions[0].user_text,
    'Here are my answers:\n\n1. New question?\nAnswer: Navigator');
});

test('two Builder chats keep their requests, drafts, steering and Stop separate', async () => {
  const h = harness();
  await h.openBuilderChat('a');
  h.node('player-input').value = 'Make a scout';
  const first = h.submitInput('Make a scout');
  await h.openBuilderChat('b');
  assert.equal(h.node('send-btn').disabled, false);
  assert.equal(h.node('stop-btn').disabled, true);
  h.node('player-input').value = 'Make a setting';
  const second = h.submitInput('Make a setting');
  await h.flush();
  assert.deepEqual(h.calls.submissions.map((c) => c.session_id), ['a', 'b']);
  assert.notEqual(h.calls.submissions[0].attempt_id, h.calls.submissions[1].attempt_id);
  assert.deepEqual(h.calls.heartbeat.map((c) => c[0]), ['a', 'b']);
  await h.submitInput('Use a desert');
  assert.equal(h.calls.steering[0][0], 'b');
  h.node('player-input').value = 'A new unsent draft';
  h.pending.get(h.calls.submissions[0].attempt_id).resolve({ status: 'completed' });
  await first;
  assert.equal(h.state.activeSessionId, 'b');
  assert.equal(h.node('player-input').value, 'A new unsent draft');
  assert.equal(h.node('stop-btn').disabled, false);
  assert.equal(h.state.sessionActivities.get('a').phase, 'completed');
  assert.equal(h.state.sessionActivities.get('b').phase, 'working');
  assert.match(h.node('builder-chat-rail').innerHTML, /Completed/);
  h.state.bridge.interrupt_provider_stream = async (...args) => {
    h.calls.stop.push(args);
    h.pending.get(args[1]).reject(new Error('cancelled'));
  };
  await h.stop();
  assert.deepEqual(h.calls.stop[0], ['b', h.calls.submissions[1].attempt_id]);
  await second;
  assert.equal(h.state.sessionActivities.get('b').phase, 'stopped');
  assert.equal(h.node('player-input').value, 'A new unsent draft');
});

test('host dictation bridge passes identity and language without audio or submission fields', async () => {
  const h = harness();
  const calls = [];
  h.window.__TAURI__ = { core: { invoke: async (...args) => { calls.push(args); } } };
  const bridge = h.createHostBridge();
  await bridge.dictation_capabilities();
  await bridge.dictation_capabilities('capture');
  await bridge.dictation_start('capture', 'installed-language');
  await bridge.dictation_stop('capture');
  await bridge.dictation_cancel('capture');
  assert.deepEqual(JSON.parse(JSON.stringify(calls)), [
    ['dictation_capabilities'], ['dictation_capabilities', { id: 'capture' }],
    ['dictation_start', { id: 'capture', engine: 'installed-language' }],
    ['dictation_stop', { id: 'capture' }], ['dictation_cancel', { id: 'capture' }],
  ]);
});

test('host bridge carries structured question refs and exact answer values to the native command', async () => {
  const h = harness();
  const calls = [];
  h.window.__TAURI__ = { core: { invoke: async (...args) => { calls.push(args); } } };
  const bridge = h.createHostBridge();
  const answers = [{ question_message_id: 'question', value: '  Rowan\n<watcher>  ', custom: false }];
  await bridge.submit_session_input({ session_id: 'a', attempt_id: 'attempt', message_id: 'answer',
    user_text: 'genuine input', builder_question_answers: answers });
  assert.equal(calls[0][0], 'submit_session_input');
  assert.deepEqual(calls[0][1].builderQuestionAnswers, answers);
  await bridge.submit_session_input({ session_id: 'a', user_text: 'Plain chat' });
  assert.equal('builderQuestionAnswers' in calls[1][1], false);
});

test('cancel during language discovery prevents native capture and keeps the draft', async () => {
  const h = harness();
  await h.openBuilderChat('a');
  const capabilities = deferred();
  let starts = 0, loadingId;
  const cancellations = [];
  h.state.bridge.dictation_capabilities = id => { loadingId = id; return capabilities.promise; };
  h.state.bridge.dictation_start = async () => { starts += 1; };
  h.state.bridge.dictation_stop = async () => 'words';
  h.state.bridge.dictation_cancel = async id => { cancellations.push(id); };
  h.initDictation(); h.node('player-input').value = 'Keep this draft';
  const pending = h.getDictation().start();
  h.getDictation().cancel();
  capabilities.resolve({ engines: [{ id: 'test', language: 'en-GB' }] });
  await pending;
  assert.equal(starts, 0);
  assert.equal(typeof loadingId, 'string');
  assert.deepEqual(cancellations, [loadingId]);
  assert.equal(h.node('player-input').value, 'Keep this draft');
  assert.equal(h.calls.submissions.length, 0);
});

test('unavailable local speech leaves typing and explicit retry available', async () => {
  const h = harness();
  await h.openBuilderChat('a');
  let starts = 0;
  h.state.bridge.dictation_capabilities = async () => ({ engines: [] });
  h.state.bridge.dictation_start = async () => { starts += 1; };
  h.state.bridge.dictation_stop = async () => '';
  h.state.bridge.dictation_cancel = async () => {};
  h.initDictation(); h.node('player-input').value = 'Keep this draft';
  await h.getDictation().start();
  assert.equal(h.getDictation().snapshot().phase, 'error');
  assert.match(h.getDictation().snapshot().message, /Local dictation is unavailable/);
  assert.equal(starts, 0);
  assert.equal(h.node('player-input').disabled, false);
  assert.equal(h.node('player-input').value, 'Keep this draft');
});

test('missing local model offers explicit setup without capturing or sending the draft', async () => {
  const h = harness(); await h.openBuilderChat('a');
  let ready = false, starts = 0;
  const preparation = deferred();
  h.state.bridge.dictation_capabilities = async () => ({ ready, engines: [{ id: 'en', language: 'en' }],
    devices: [{ id: 'default', label: 'System default: Test microphone' }] });
  h.state.bridge.dictation_start = async () => { starts++; };
  h.state.bridge.dictation_stop = async () => 'words';
  h.state.bridge.dictation_cancel = async () => {};
  h.state.bridge.dictation_prepare = () => preparation.promise;
  h.initDictation(); h.node('player-input').value = 'Keep my typed action';
  await h.getDictation().start();
  assert.match(h.getDictation().snapshot().message, /Download the local speech model/);
  assert.equal(h.node('settings-overlay').hidden, false);
  assert.equal(h.node('settings-panel-dictation').hidden, false);
  assert.equal(h.node('dictation-download').hidden, false);
  h.node('dictation-download').dispatchEvent({ type: 'click' }); await h.flush();
  assert.match(h.node('dictation-model-status').textContent, /Downloading/);
  assert.equal(h.node('dictation-toggle').disabled, true);
  assert.equal(h.node('player-input').disabled, false);
  ready = true; preparation.resolve({ status: 'ready' }); await h.flush();
  assert.match(h.node('dictation-model-status').textContent, /ready/);
  assert.equal(starts, 0);
  assert.equal(h.calls.submissions.length, 0);
  assert.equal(h.node('player-input').value, 'Keep my typed action');
  await h.getDictation().start(); assert.equal(starts, 1);
  h.getDictation().cancel();
});

test('cancelling setup ignores late completion and keeps typing available', async () => {
  const h = harness(); await h.openBuilderChat('a');
  const preparation = deferred(), cancellations = [];
  h.state.bridge.dictation_capabilities = async () => ({ ready: false, engines: [{ id: 'en', language: 'en' }] });
  h.state.bridge.dictation_start = async () => { throw new Error('must not capture during setup'); };
  h.state.bridge.dictation_stop = async () => '';
  h.state.bridge.dictation_cancel = async id => cancellations.push(id);
  h.state.bridge.dictation_prepare = () => preparation.promise;
  h.initDictation(); h.node('player-input').value = 'My preserved draft';
  await h.getDictation().start();
  h.node('dictation-download').dispatchEvent({ type: 'click' }); await h.flush();
  h.node('dictation-download').dispatchEvent({ type: 'click' }); await h.flush();
  const before = h.node('dictation-model-status').textContent;
  assert.match(before, /cancelled/);
  preparation.resolve({ status: 'ready' }); await h.flush();
  assert.equal(h.node('dictation-model-status').textContent, before);
  assert.ok(cancellations.length >= 1);
  assert.equal(h.node('player-input').disabled, false);
  assert.equal(h.node('player-input').value, 'My preserved draft');
  assert.equal(h.calls.submissions.length, 0);
});

test('explicit language and microphone selections reach the capture contract unchanged', async () => {
  const h = harness(); await h.openBuilderChat('a'); const starts = [];
  h.state.bridge.dictation_capabilities = async () => ({ ready: true,
    engines: [{ id: 'auto', language: 'auto' }, { id: 'es', language: 'es' }],
    devices: [{ id: 'default', label: 'System default' }, { id: 'd-2-test', label: 'Selected input' }] });
  h.state.bridge.dictation_start = async (...args) => starts.push(args);
  h.state.bridge.dictation_stop = async () => '';
  h.state.bridge.dictation_cancel = async () => {};
  h.initDictation();
  h.node('dictation-language').value = 'es'; h.node('dictation-device').value = 'd-2-test';
  await h.getDictation().start();
  assert.equal(starts.length, 1);
  assert.equal(starts[0][1], 'es'); assert.equal(starts[0][2], 'd-2-test');
  h.getDictation().cancel();
});

test('a disappeared selected microphone is retained for explicit correction, never replaced by default', async () => {
  const h = harness(); await h.openBuilderChat('a'); const starts = [];
  h.state.bridge.dictation_capabilities = async () => ({ ready: true,
    engines: [{ id: 'en', language: 'en' }], devices: [{ id: 'default', label: 'System default' }] });
  h.state.bridge.dictation_start = async (...args) => { starts.push(args); throw 'device'; };
  h.state.bridge.dictation_stop = async () => '';
  h.state.bridge.dictation_cancel = async () => {};
  h.initDictation(); h.node('player-input').value = 'Keep my correction';
  h.node('dictation-device').value = 'd-2-unplugged';
  await h.getDictation().start();
  assert.equal(starts[0][2], 'd-2-unplugged');
  assert.equal(h.node('dictation-device').value, 'd-2-unplugged');
  assert.match(h.getDictation().snapshot().message, /selected microphone/);
  assert.equal(h.node('player-input').value, 'Keep my correction');
  assert.equal(h.calls.submissions.length, 0);
});

test('model download failure is redacted, preserves the draft and allows explicit retry', async () => {
  const h = harness(); await h.openBuilderChat('a'); let attempts = 0, ready = false;
  h.state.bridge.dictation_capabilities = async () => ({ ready, engines: [{ id: 'en', language: 'en' }] });
  h.state.bridge.dictation_start = async () => { throw new Error('setup must not capture'); };
  h.state.bridge.dictation_stop = async () => '';
  h.state.bridge.dictation_cancel = async () => {};
  h.state.bridge.dictation_prepare = async () => {
    attempts++; if (attempts === 1) throw 'private network details'; ready = true; return { status: 'ready' };
  };
  h.initDictation(); h.node('player-input').value = 'Keep this action';
  await h.getDictation().start();
  h.node('dictation-download').dispatchEvent({ type: 'click' }); await h.flush();
  assert.match(h.node('dictation-model-status').textContent, /download failed/);
  assert.doesNotMatch(h.node('dictation-model-status').textContent, /private/);
  assert.equal(h.node('player-input').value, 'Keep this action');
  h.node('dictation-download').dispatchEvent({ type: 'click' }); await h.flush();
  assert.equal(attempts, 2);
  assert.match(h.node('dictation-model-status').textContent, /ready/);
  assert.equal(h.calls.submissions.length, 0);
});

test('late readiness metadata cannot overwrite a cancelled setup state', async () => {
  const h = harness(); await h.openBuilderChat('a'); const metadata = deferred(); let reads = 0;
  h.state.bridge.dictation_capabilities = () => ++reads <= 2
    ? Promise.resolve({ ready: false, engines: [{ id: 'en', language: 'en' }] }) : metadata.promise;
  h.state.bridge.dictation_start = async () => {};
  h.state.bridge.dictation_stop = async () => '';
  h.state.bridge.dictation_cancel = async () => {};
  h.state.bridge.dictation_prepare = async () => ({ status: 'ready' });
  h.initDictation(); h.node('player-input').value = 'Keep my draft';
  await h.getDictation().start();
  h.node('dictation-download').dispatchEvent({ type: 'click' }); await h.flush();
  assert.equal(reads, 3); // initial attempt, actual Settings opening, then completed-download refresh
  h.node('dictation-download').dispatchEvent({ type: 'click' }); await h.flush();
  const cancelled = h.node('dictation-model-status').textContent;
  metadata.resolve({ ready: true, engines: [{ id: 'en', language: 'en' }] }); await h.flush();
  assert.match(cancelled, /cancelled/);
  assert.equal(h.node('dictation-model-status').textContent, cancelled);
  assert.equal(h.node('player-input').value, 'Keep my draft');
  assert.equal(h.calls.submissions.length, 0);
});

for (const accepted of [true, false]) for (const early of [true, false]) test(`Builder ${accepted ? 'accepted' : 'rejected'} steering preserves dictation ownership (${early ? 'during' : 'after'} request)`, async () => {
  const h = harness();
  await h.openBuilderChat('a');
  const running = h.submitInput('Make a scout');
  await h.flush();
  const transcript = deferred();
  const steering = deferred();
  let cancelled = 0;
  h.state.bridge.dictation_capabilities = async () => ({ engines: [{ id: 'test', language: 'en-GB', label: 'English' }] });
  h.state.bridge.dictation_start = async () => {};
  h.state.bridge.dictation_stop = () => transcript.promise;
  h.state.bridge.dictation_cancel = async () => { cancelled += 1; };
  h.state.bridge.steer_session = () => steering.promise;
  h.initDictation();
  const input = h.node('player-input');
  input.value = 'Use a desert'; input.setSelectionRange(input.value.length, input.value.length);
  const dictation = h.getDictation();
  await dictation.start();
  const stopping = dictation.stop();
  const sending = h.submitInput(input.value);
  if (early) { transcript.resolve('late captured words'); await stopping; }
  if (accepted) steering.resolve({}); else steering.reject(new Error('rejected'));
  await sending;
  if (!early) transcript.resolve('late captured words');
  await stopping;
  assert.equal(input.value, accepted ? '' : 'Use a desert');
  assert.equal(dictation.snapshot().transcript, '');
  assert.equal(cancelled, 1);
  assert.equal(h.calls.submissions.length, 1);
  h.pending.get(h.calls.submissions[0].attempt_id).resolve({ status: 'completed' });
  await running;
});

test('Stop waits for owner cancellation to settle before starting another request', async () => {
  const h = harness();
  await h.openBuilderChat('a');
  const oldRequest = h.submitInput('First');
  const stopping = h.stop();
  await h.flush();
  assert.equal(h.state.sessionActivities.get('a').phase, 'stopping');
  assert.equal(h.node('stop-btn').disabled, true);
  h.pending.get(h.calls.submissions[0].attempt_id).reject(new Error('late cancellation'));
  await stopping;
  await oldRequest;
  const newRequest = h.submitInput('Second');
  const current = h.state.sessionActivities.get('a');
  assert.equal(h.state.sessionActivities.get('a'), current);
  assert.equal(current.phase, 'working');
  assert.equal(h.node('stop-btn').disabled, false);
  assert.ok(h.timers.has(current.heartbeatTimer));
  assert.ok(h.timers.has(current.projectionTimer));
  h.pending.get(h.calls.submissions[1].attempt_id).resolve({ status: 'completed' });
  await newRequest;
});

test('a saved stopped outcome read during Stop keeps the request stopped when it settles', async () => {
  const h = harness();
  await h.openBuilderChat('a');
  const request = h.submitInput('First');
  await h.flush();
  const interrupt = deferred();
  h.state.bridge.interrupt_provider_stream = () => interrupt.promise;
  const stopping = h.stop();
  await h.flush();
  const attemptId = h.calls.submissions[0].attempt_id;
  h.state.bridge.session_context = async () => ({ messages: [], activity: { attempt_id: attemptId, status: 'stopped' } });
  await h.renderBuilderSession('a');
  assert.equal(h.state.sessionActivities.get('a').phase, 'stopped');
  h.pending.get(attemptId).resolve({ status: 'completed' });
  await request;
  assert.equal(h.state.sessionActivities.get('a').phase, 'stopped');
  assert.equal(h.state.sessionActivities.get('a').terminalLabel, 'Stopped');
  interrupt.resolve();
  await stopping;
  assert.equal(h.state.sessionActivities.get('a').phase, 'stopped');
});

test('a late projection cannot repaint another chat or a newer attempt', async () => {
  const h = harness();
  await h.openBuilderChat('a');
  const late = deferred();
  const originalRead = h.state.bridge.session_context;
  h.state.bridge.session_context = (id) => id === 'a' ? late.promise : originalRead(id);
  const painting = h.renderBuilderSession('a');
  await h.openBuilderChat('b');
  late.resolve({ messages: [{ kind: 'talk', content: { text: 'Late answer a' } }] });
  await painting;
  assert.match(h.node('chronology').dataset.chronologyHtml, /Answer b/);
  assert.doesNotMatch(h.node('chronology').dataset.chronologyHtml, /Late answer a/);
});

test('reload reconnects all working chats without navigating or losing a transient failure', async () => {
  const h = harness();
  await h.openBuilderChat('a');
  const a = h.submitInput('A');
  await h.openBuilderChat('b');
  const b = h.submitInput('B');
  await h.flush();
  h.signalActiveStreamDisconnect();
  assert.deepEqual(h.calls.disconnect.map((c) => c[0]), ['a', 'b']);
  const restored = harness(new Map(h.storage));
  const originalReconnect = restored.state.bridge.reconnect_provider_stream;
  restored.state.bridge.reconnect_provider_stream = (id, ...args) => {
    if (id === 'a') return Promise.reject(new Error('temporary observation failure'));
    return originalReconnect(id, ...args);
  };
  await restored.restoreDisconnectedStream();
  assert.equal(restored.state.activeSessionId, null);
  assert.equal(restored.state.sessionActivities.get('a').phase, 'working');
  assert.equal(restored.state.sessionActivities.get('b').phase, 'working');
  const hints = JSON.parse(restored.storage.get('sylvia-gm-disconnected-stream'));
  assert.equal(hints.streams.length, 2);
  assert.equal(restored.calls.reconnect[0][0], 'b');
  for (const command of h.calls.submissions) h.pending.get(command.attempt_id).resolve({ status: 'completed' });
  await Promise.all([a, b]);
});

test('a rejected reconnect reports only a session that is still working as Reconnecting', async () => {
  const completed = harness();
  await completed.openBuilderChat('a');
  const work = completed.submitInput('Finish this response');
  await completed.flush();
  const completedActivity = completed.state.sessionActivities.get('a');
  const reconnectResult = deferred();
  completed.state.bridge.reconnect_provider_stream = () => reconnectResult.promise;
  const reconnecting = completed.reconnect(
    completedActivity.attemptId,
    completedActivity.acknowledgedSequence,
    completedActivity.attachmentGeneration,
    completedActivity,
  );

  completed.pending.get(completedActivity.attemptId).resolve({ status: 'completed' });
  await work;
  assert.equal(completedActivity.phase, 'completed');
  assert.equal(completed.node('session-status-text').textContent, '');
  assert.equal(completed.node('session-status-text').hidden, true);

  reconnectResult.reject(new Error('late reconnect observation failure'));
  await reconnecting;

  assert.equal(completedActivity.phase, 'completed');
  assert.equal(completed.node('session-status-text').textContent, '');
  assert.equal(completed.node('session-status-text').hidden, true);
  assert.equal(completed.node('send-btn').disabled, false);
  assert.equal(completed.node('stop-btn').disabled, true);

  const working = harness();
  await working.openBuilderChat('a');
  const unfinished = working.submitInput('Keep this response running');
  await working.flush();
  const workingActivity = working.state.sessionActivities.get('a');
  working.state.bridge.reconnect_provider_stream = async () => {
    throw new Error('temporary reconnect observation failure');
  };

  await working.reconnect(
    workingActivity.attemptId,
    workingActivity.acknowledgedSequence,
    workingActivity.attachmentGeneration,
    workingActivity,
  );

  assert.equal(workingActivity.phase, 'working');
  assert.equal(working.node('session-status-text').textContent, 'Reconnecting…');
  assert.equal(working.node('send-btn').disabled, false);
  assert.equal(working.node('stop-btn').disabled, false);

  working.pending.get(workingActivity.attemptId).resolve({ status: 'completed' });
  await unfinished;
});

function configureGM(h) {
  const session = { session_id: 'gm', role: 'dm', status: 'active', provider_id: 'test', model_id: 'test' };
  h.state.campaigns = [{ campaign_id: 'campaign', display_name: 'Campaign', lifecycle: 'active',
    sessions: [session], session_id: 'gm', writer: 'dm', turn_id: 'turn' }];
  h.state.bridge.snapshot = async () => ({ campaign_id: 'campaign', display_name: 'Campaign',
    lifecycle: 'active', writer: 'dm', revision: 1 });
  h.state.bridge.player_projection = async () => [];
  h.state.bridge.stream_heartbeat = async (...args) => {
    h.calls.heartbeat.push(args); return { attachment_generation: 3 };
  };
  h.state.bridge.interrupt_stream = async (...args) => h.calls.stop.push(args);
}

test('GM history hides the system contract, ready reference and provider records', async () => {
  const h = harness();
  configureGM(h);
  const reply = { text: 'The gate opens.' };
  h.state.bridge.session_history_page = async () => ({ latest_sequence: 5, messages: [
    { sequence: 1, message_id: 'user-1', kind: 'user', content: { text: 'Knock.' } },
    { sequence: 2, message_id: 'contract', kind: 'evidence',
      content: { kind: 'gm_system_contract', text: 'SECRET CONTRACT' } },
    { sequence: 3, message_id: 'ready', kind: 'evidence',
      content: { kind: 'ready_to_begin_reference', text: 'SECRET READY' } },
    { sequence: 4, message_id: 'request', kind: 'evidence',
      content: { kind: 'provider_request', text: 'SECRET PROVIDER' } },
    { sequence: 5, message_id: 'reply-1', kind: 'canonical_reference', canonical_sequence: 1,
      content: { event_type: 'talk', safe_payload: reply } },
  ] });
  h.state.bridge.player_projection_page = async () => [{ kind: 'talk', sequence: 1, safe_payload: reply }];
  await h.openCampaign('campaign', 'gm');
  const html = h.node('chronology').dataset.chronologyHtml;
  assert.match(html, /Knock\./);
  assert.match(html, /The gate opens\./);
  assert.doesNotMatch(html, /SECRET/);
});

/**
 * A reopened GM chat whose saved replies are `replies`, each [canonical sequence, attempt, text],
 * after one player message; the Story's markup. `page` adds to the saved history page.
 * @param {[number, string, string][]} replies
 * @param {Record<string, unknown>} [page]
 */
async function savedReplies(replies, page = {}) {
  const h = harness();
  configureGM(h);
  const reply = (/** @type {string} */ text) => ({ text, response_blocks: [{ kind: 'narration', text }] });
  h.state.bridge.session_history_page = async () => ({ ...page, latest_sequence: 1 + replies.length * 2, messages: [
    { sequence: 1, message_id: 'user-1', kind: 'user', content: { text: 'We wake.' } },
    ...replies.flatMap(([canonical, , text], index) => [
      { sequence: 2 + index * 2, message_id: `reference-${index}`, kind: 'evidence',
        content: { kind: 'provider_final_response_reference', response_id: `r-${index}` } },
      { sequence: 3 + index * 2, message_id: `reply-${index}`, kind: 'canonical_reference',
        canonical_sequence: canonical, content: { event_type: 'talk', safe_payload: reply(text) } },
    ]),
  ] });
  h.state.bridge.player_projection_page = async () => replies.map(([sequence, attempt, text]) => (
    { kind: 'talk', sequence, attempt_id: attempt, provisional: false, text, safe_payload: reply(text) }));
  await h.openCampaign('campaign', 'gm');
  return String(h.node('chronology').dataset.chronologyHtml);
}
/** @param {string} html @param {string} text */
const drawn = (html, text) => html.split(text).length - 1;
/** @param {string} html */
const replyCards = (html) => (html.match(/class="story-card talk" data-chronology-key="narration-/g) || []).length;

test('a GM reply saved twice in a row under the same attempt is drawn once', async () => {
  const once = await savedReplies([[1, 'attempt-start', 'Green light comes through the leaves.']]);
  const twice = await savedReplies([
    [1, 'attempt-start', 'Green light comes through the leaves.'],
    [2, 'attempt-start', 'Green light comes through the leaves.'],
  ]);
  assert.ok(drawn(once, 'Green light comes through the leaves.') > 0);
  assert.equal(drawn(twice, 'Green light comes through the leaves.'), drawn(once, 'Green light comes through the leaves.'));
});

test('different replies, and the same words under different attempts or apart, are all drawn', async () => {
  const one = drawn(await savedReplies([[1, 'a', 'The road bends.']]), 'The road bends.');
  const html = await savedReplies([
    [1, 'a', 'The road bends.'],
    [2, 'a', 'A wolf howls.'],
    [3, 'b', 'A wolf howls.'],
    [5, 'b', 'A wolf howls.'],
  ]);
  assert.equal(drawn(html, 'The road bends.'), one);
  assert.equal(drawn(html, 'A wolf howls.'), one * 3);
});

test('a GM reply that repeats the turn\'s earlier replies joined is not drawn; the replies stay', async () => {
  const one = drawn(await savedReplies([[1, 'a', 'The wolf lunges.']]), 'The wolf lunges.');
  for (const joined of ['The wolf lunges.\n\nIt misses.\n\nNeri steps back.', 'The wolf lunges. It misses.\n\nNeri steps back.']) {
    const html = await savedReplies([
      [1, 'a', 'The wolf lunges.'],
      [3, 'a', 'It misses.'],
      [4, 'a', 'Neri steps back.'],
      [5, 'a', joined],
    ]);
    for (const words of ['The wolf lunges.', 'It misses.', 'Neri steps back.']) assert.equal(drawn(html, words), one, words);
    assert.ok(html.indexOf('The wolf lunges.') < html.indexOf('It misses.'));
    assert.ok(html.indexOf('It misses.') < html.indexOf('Neri steps back.'));
    assert.equal(replyCards(html), 3);
  }
});

test('a GM reply with any words of its own, or not straight after the replies it repeats, is drawn in full', async () => {
  const one = drawn(await savedReplies([[1, 'a', 'The wolf lunges.']]), 'The wolf lunges.');
  for (const [replies, label] of [
    [[[1, 'a', 'The wolf lunges.'], [2, 'a', 'It misses.'], [3, 'a', 'The wolf lunges.\n\nIt misses.\n\nThe wolf flees.']], 'words after'],
    [[[1, 'a', 'The wolf lunges.'], [2, 'a', 'It misses.'], [3, 'a', 'Then: The wolf lunges.\n\nIt misses.']], 'words before'],
    [[[1, 'a', 'The wolf lunges.'], [2, 'a', 'It misses.'], [3, 'a', 'It misses.\n\nThe wolf lunges.']], 'out of order'],
    [[[1, 'a', 'The wolf lunges.'], [2, 'a', 'It misses.'], [3, 'a', 'The wolf lunges.It misses.']], 'run together'],
    [[[1, 'a', 'The wolf lunges.'], [2, 'a', 'It misses.'], [3, 'b', 'The wolf lunges.\n\nIt misses.']], 'another attempt'],
    [[[1, 'a', 'The wolf lunges.'], [2, 'a', 'It misses.'], [4, 'a', 'The wolf lunges.\n\nIt misses.']], 'apart'],
  ]) {
    const html = await savedReplies(/** @type {[number, string, string][]} */ (replies));
    assert.equal(drawn(html, 'The wolf lunges.'), one * 2, String(label));
  }
});

test('what follows a GM reply that is not drawn keeps its place', async () => {
  for (const copy of ['It misses.', 'The wolf lunges.\n\nIt misses.']) {
    const html = await savedReplies(
      [
        [1, 'a', 'The wolf lunges.'],
        [2, 'a', 'It misses.'],
        [3, 'a', copy],
      ],
      {
        campaign_ending: { ending_id: 'ending-1', act_number: null, after_message_id: 'reply-2', open_world: true },
        act_markers: [{ act_number: 1, status: 'complete', after_message_id: 'reply-2' }],
      },
    );
    assert.equal(replyCards(html), 2, copy);
    assert.match(html, /Act 1 complete/, copy);
    assert.match(html, /Continue adventuring/, copy);
    assert.ok(html.indexOf('It misses.') < html.indexOf('Act 1 complete'), copy);
  }
});

test('a GM reply that repeats the turn\'s earlier replies is not drawn when it arrives in play either', async () => {
  const h = harness();
  configureGM(h);
  h.state.bridge.session_history_page = async () => ({ messages: [], latest_sequence: 0 });
  await h.openCampaign('campaign', 'gm');
  let completed = false;
  const reply = (/** @type {string} */ text) => ({ text, response_blocks: [{ kind: 'narration', text }] });
  const replies = /** @type {[number, string][]} */ ([
    [1, 'The wolf lunges.'],
    [2, 'It misses.'],
    [3, 'The wolf lunges.\n\nIt misses.'],
  ]);
  h.state.bridge.session_history_page = async () => completed
    ? { latest_sequence: 1 + replies.length, messages: [
      { sequence: 1, message_id: 'user-1', kind: 'user', content: { text: 'We hold.' } },
      ...replies.map(([canonical, text]) => ({ sequence: 1 + canonical, message_id: `reply-${canonical}`,
        kind: 'canonical_reference', canonical_sequence: canonical, content: { event_type: 'talk', safe_payload: reply(text) } })),
    ] }
    : { messages: [], latest_sequence: 0 };
  h.state.bridge.player_projection_page = async () => completed
    ? replies.map(([sequence, text]) => ({ kind: 'talk', sequence, attempt_id: 'a', provisional: false, text, safe_payload: reply(text) }))
    : [];
  const submitting = h.submitInput('We hold.');
  await h.flush();
  completed = true;
  h.pending.get(h.calls.submissions[0].attempt_id).resolve({ status: 'completed' });
  await submitting;
  await h.flush();
  const html = String(h.node('chronology').dataset.chronologyHtml);
  const reopened = await savedReplies(replies.map(([sequence, text]) => [sequence, 'a', text]));
  assert.ok(drawn(html, 'It misses.') > 0);
  assert.equal(drawn(html, 'The wolf lunges.'), drawn(reopened, 'The wolf lunges.'));
  assert.equal(drawn(html, 'It misses.'), drawn(reopened, 'It misses.'));
  assert.equal(replyCards(html), 2);
  assert.equal(replyCards(reopened), 2);
});

test('the words of a reply stay on the page from the moment they are written until the history has them', async () => {
  const h = harness();
  configureGM(h);
  h.state.bridge.session_history_page = async () => ({ messages: [], latest_sequence: 0 });
  await h.openCampaign('campaign', 'gm');
  const player = { sequence: 1, message_id: 'user-1', kind: 'user', content: { text: 'We rest.' } };
  const first = 'The fire burns low.';
  const last = 'Somewhere below, a door closes.';
  /** @type {string[]} */
  let inHistory = [];
  /** @type {Record<string, unknown>[]} */
  let projections = [];
  h.state.bridge.session_history_page = async () => ({
    latest_sequence: 1 + inHistory.length,
    messages: [player, ...inHistory.map((text, index) => ({ sequence: 2 + index, message_id: `reply-${index}`,
      kind: 'canonical_reference', canonical_sequence: 4 + index,
      content: { event_type: 'talk', safe_payload: { text } } }))],
    latest_canonical_sequence: 3 + inHistory.length,
  });
  h.state.bridge.player_projection_page = async () => projections;
  const submitting = h.submitInput('We rest.');
  await h.flush();
  const attempt_id = h.calls.submissions[0].attempt_id;
  const live = (/** @type {string} */ text) => (
    { kind: 'talk', sequence: null, provisional: true, attempt_id, text, safe_payload: { text } });
  const saved = (/** @type {number} */ sequence, /** @type {string} */ text) => (
    { kind: 'talk', sequence, provisional: false, attempt_id, text, safe_payload: { text } });
  const look = async (/** @type {[string[], Record<string, unknown>[]]} */ [history, projected]) => {
    inHistory = history;
    projections = projected;
    await h.window.SylviaGMFrontend.renderPlayerProjection('campaign', 'gm');
    return String(h.node('chronology').dataset.chronologyHtml);
  };
  const steps = /** @type {[string, [string[], Record<string, unknown>[]], string[]][]} */ ([
    ['the first words come in', [[], [live('The fire')]], ['The fire']],
    ['more of them', [[], [live(first)]], [first]],
    ['they are being saved and no read has them', [[], []], [first]],
    ['the owner has them saved and the history does not', [[], [saved(4, first)]], [first]],
    ['the next words come in beside them', [[], [saved(4, first), live(last)]], [first, last]],
    ['the history has the first', [[first], [saved(4, first), live(last)]], [first, last]],
    ['the last ones are being saved', [[first], [saved(4, first)]], [first, last]],
    ['the owner has both', [[first], [saved(4, first), saved(5, last)]], [first, last]],
    ['a second copy of both is saved', [[first], [saved(4, first), saved(5, last), saved(6, `${first}\n\n${last}`)]],
      [first, last]],
    ['the history has both', [[first, last], [saved(4, first), saved(5, last)]], [first, last]],
  ]);
  for (const [name, reads, words] of steps) {
    const html = await look(reads);
    for (const text of words) assert.equal(drawn(html, text), 1, `${name}: ${text}`);
    if (words.length === 2) assert.ok(html.indexOf(first) < html.indexOf(last), name);
  }
  // The reply ends with its last words still on their way into the history.
  await look([[first], [saved(4, first), live(last)]]);
  inHistory = [first];
  projections = [saved(4, first)];
  h.pending.get(attempt_id).resolve({ status: 'completed' });
  await submitting;
  await h.flush();
  assert.equal(drawn(String(h.node('chronology').dataset.chronologyHtml), last), 1);
  assert.equal(drawn(await look([[first, last], [saved(4, first), saved(5, last)]]), last), 1);
  assert.equal(replyCards(String(h.node('chronology').dataset.chronologyHtml)), 2);
});

for (const pendingPoll of [false, true]) {
  test(`completed GM reply refreshes history after submission (pending poll: ${pendingPoll})`, async () => {
    const h = harness();
    configureGM(h);
    h.state.bridge.session_history_page = async () => ({ messages: [], latest_sequence: 0 });
    await h.openCampaign('campaign', 'gm');
    const stale = deferred();
    let completed = false;
    const reads = [];
    const reply = { text: 'The gate opens.', response_blocks: [
      { kind: 'narration', text: 'The gate opens.' },
      { kind: 'npc_dialogue', text: 'Welcome back.', speaker_name: 'Gatekeeper' },
    ] };
    const oldPage = { latest_sequence: 2, messages: [
      { sequence: 1, message_id: 'user-1', kind: 'user', content: { text: 'Knock.' } },
      { sequence: 2, message_id: 'activity-1', kind: 'evidence',
        content: { kind: 'gm_turn_activity', status: 'turn_completed' } },
    ] };
    h.state.bridge.session_history_page = async () => {
      reads.push(completed);
      if (!completed) return pendingPoll ? stale.promise : oldPage;
      return { latest_sequence: 3, messages: [...oldPage.messages,
        { sequence: 3, message_id: 'reply-1', kind: 'canonical_reference', canonical_sequence: 1,
          content: { event_type: 'talk', safe_payload: reply } },
      ] };
    };
    h.state.bridge.player_projection_page = async () => completed
      ? [{ kind: 'talk', sequence: 1, safe_payload: reply }] : [];
    const submitting = h.submitInput('Knock.');
    await h.flush();
    completed = true;
    h.pending.get(h.calls.submissions[0].attempt_id).resolve({ status: 'completed' });
    await h.flush();
    stale.resolve(oldPage);
    await submitting;
    await h.flush();
    const html = h.node('chronology').dataset.chronologyHtml;
    assert.match(html, /The gate opens/);
    assert.match(html, /Welcome back/);
    assert.deepEqual(reads, [false, true], 'completion must obtain a post-completion history page');
    assert.equal((html.match(/The gate opens/g) || []).length, 1);
    assert.equal(h.calls.submissions.length, 1);
    assert.equal(h.state.sessionActivities.get('gm').phase, 'completed');
  });
}

test('failed final GM history read offers display recovery without repeating inference', async () => {
  const h = harness();
  configureGM(h);
  const retryDisplay = element();
  h.node('chronology').querySelector = (selector) => selector === '[data-retry-display]' ? retryDisplay : null;
  h.state.bridge.session_history_page = async () => ({ messages: [], latest_sequence: 0 });
  await h.openCampaign('campaign', 'gm');
  const stale = deferred();
  let reads = 0;
  h.state.bridge.session_history_page = async () => {
    if (++reads === 1) return stale.promise;
    throw new Error('History transport unavailable');
  };
  const submitting = h.submitInput('Look around.');
  await h.flush();
  h.pending.get(h.calls.submissions[0].attempt_id).resolve({ status: 'completed' });
  await h.flush();
  stale.reject(new Error('Old poll failed too'));
  await submitting;
  assert.equal(reads, 2, 'a failed invalidated poll must not suppress the fresh read');
  assert.match(h.node('chronology').dataset.chronologyHtml, /could not be loaded/);
  assert.match(h.node('chronology').dataset.chronologyHtml, /Retry loading/);
  assert.equal(h.state.sessionActivities.get('gm').phase, 'completed');
  h.state.bridge.session_history_page = async () => ({ latest_sequence: 1, messages: [
    { sequence: 1, message_id: 'reply', kind: 'canonical_reference', canonical_sequence: 1,
      content: { event_type: 'talk', safe_payload: { text: 'The saved room description.' } } },
  ] });
  retryDisplay.dispatchEvent({ type: 'click' });
  await h.flush();
  await h.flush();
  assert.match(h.node('chronology').dataset.chronologyHtml, /The saved room description/);
  assert.doesNotMatch(h.node('chronology').dataset.chronologyHtml, /could not be loaded/);
  assert.equal(h.calls.submissions.length, 1);
});

test('invalidated GM history cannot replace a newer selected chat', async () => {
  const h = harness();
  configureGM(h);
  h.state.bridge.session_history_page = async () => ({ messages: [], latest_sequence: 0 });
  await h.openCampaign('campaign', 'gm');
  const stale = deferred();
  const reads = [];
  h.state.bridge.session_history_page = async (id) => {
    reads.push(id);
    if (id === 'gm') return stale.promise;
    return { messages: [{ sequence: 1, message_id: 'builder', kind: 'talk',
      content: { text: 'New selected Builder history.' } }], latest_sequence: 1 };
  };
  const submitting = h.submitInput('Look around.');
  await h.flush();
  h.pending.get(h.calls.submissions[0].attempt_id).resolve({ status: 'completed' });
  await h.flush();
  await h.openBuilderChat('a');
  stale.resolve({ latest_sequence: 1, messages: [{ sequence: 1, message_id: 'stale',
    kind: 'canonical_reference', canonical_sequence: 1,
    content: { event_type: 'talk', safe_payload: { text: 'Late GM reply.' } } }] });
  await submitting;
  await h.flush();
  assert.equal(h.state.activeSessionId, 'a');
  assert.match(h.node('chronology').dataset.chronologyHtml, /New selected Builder history/);
  assert.doesNotMatch(h.node('chronology').dataset.chronologyHtml, /Late GM reply/);
  assert.deepEqual(reads, ['gm', 'a']);
  assert.equal(h.calls.submissions.length, 1);
});

test('context upkeep leaves nothing in the story, finished or interrupted', async () => {
  const h = harness();
  configureGM(h);
  await h.openCampaign('campaign', 'gm');
  h.state.bridge.session_context = async () => ({ messages: [
    { kind: 'user', message_id: 'u1', content: { text: 'I open the gate.' } },
    { kind: 'evidence', message_id: 'asked', content: { kind: 'context_compaction_requested' } },
    { kind: 'evidence', message_id: 'kept', content: {
      kind: 'working_context_checkpoint', checkpoint_id: 'c1', covered_exchanges: 2,
      text: 'Context compacted · saved conversation is kept',
    } },
    { kind: 'evidence', message_id: 'cut', content: { kind: 'context_compaction_terminal', status: 'interrupted' } },
    { kind: 'evidence', message_id: 'done', content: { kind: 'context_compaction_terminal', status: 'completed' } },
  ] });
  await h.renderDMSession('campaign', 'gm');
  const story = h.node('chronology').dataset.chronologyHtml;
  assert.match(story, /I open the gate/);
  assert.doesNotMatch(story, /compact/i);
  assert.doesNotMatch(story, /interrupted/i);
  assert.doesNotMatch(story, /saved conversation/i);
});

test('the composer drops a finished progress hint while the GM keeps working', async () => {
  const h = harness();
  configureGM(h);
  await h.openCampaign('campaign', 'gm');
  const running = h.submitInput('I search the mill.');
  await h.flush();
  const command = h.calls.submissions[0];
  h.state.bridge.session_context = async () => ({ messages: [],
    context_status_hint: 'The GM is gathering their notes…' });
  await h.renderDMSession('campaign', 'gm');
  assert.match(h.node('session-status-text').textContent, /gathering their notes/);
  h.state.bridge.session_context = async () => ({ messages: [], context_status_hint: null });
  await h.renderDMSession('campaign', 'gm');
  assert.doesNotMatch(h.node('session-status-text').textContent, /gathering their notes|Compacting/);
  assert.match(h.node('session-status-text').textContent, /Streaming/);
  h.pending.get(command.attempt_id).resolve({ status: 'completed' });
  await running;
});

test('manual GM compaction uses session transport and preserves unsent player drafts', async () => {
  const h = harness();
  configureGM(h);
  await h.openCampaign('campaign', 'gm');
  h.node('player-input').value = 'Keep my next action';
  h.node('ooc-input').value = 'Keep my correction';
  const running = h.submitInput('/compact');
  await h.flush();
  const command = h.calls.submissions[0];
  assert.equal(command.user_text, '/compact');
  assert.equal(command.ooc_text, null);
  assert.equal(h.state.sessionActivities.get('gm').pendingInput, null);
  assert.equal(h.calls.heartbeat[0][0], 'gm');
  h.state.bridge.session_context = async () => ({ messages: [
    { kind: 'evidence', message_id: 'compact', content: {
      kind: 'working_context_checkpoint', summary: 'Private villain identity',
    } },
  ], context_status_hint: 'Compacting context · saved conversation is kept' });
  await h.renderDMSession('campaign', 'gm');
  assert.match(h.node('session-status-text').textContent, /Compacting context/);
  assert.doesNotMatch(h.node('chronology').innerHTML, /Private villain/);
  h.pending.get(command.attempt_id).resolve({ status: 'context_compacted' });
  await running;
  assert.equal(h.node('player-input').value, 'Keep my next action');
  assert.equal(h.node('ooc-input').value, 'Keep my correction');
  assert.equal(h.state.sessionActivities.get('gm').contextCompaction, false);
  assert.equal(h.state.sessionActivities.get('gm').ownerId, 'campaign');
});

test('automatic action response retains its campaign and both unsent drafts after navigation', async () => {
  const h = harness();
  configureGM(h);
  await h.openCampaign('campaign', 'gm');
  h.node('player-input').value = 'My next unsent action';
  h.node('ooc-input').value = 'My unsent OOC note';
  const offer = deferred();
  h.state.bridge.campaign_panels = () => offer.promise;
  const response = h.respondToPlayerAction('campaign', 'gm', 'move');
  await h.openBuilderChat('a');
  h.node('player-input').value = 'Unsent Builder text';
  offer.resolve({ response_action: {
    action_id: 'move', session_id: 'gm', automatic: true, available: true,
  }, surfaces: [] });
  await h.flush();
  assert.equal(h.calls.submissions.length, 1);
  const command = h.calls.submissions[0];
  assert.equal(command.session_id, 'gm');
  assert.equal(command.player_action_id, 'move');
  assert.equal(command.automatic_response, true);
  assert.equal(command.user_text, '');
  assert.equal(command.ooc_text, null);
  h.pending.get(command.attempt_id).resolve({ status: 'completed' });
  await response;
  assert.equal(h.node('player-input').value, 'Unsent Builder text');
  await h.openCampaign('campaign', 'gm');
  assert.equal(h.node('player-input').value, 'My next unsent action');
  assert.equal(h.node('ooc-input').value, 'My unsent OOC note');
});

/**
 * A chat whose Game Master has a saved answer to go on from. `owner` says what holds the campaign and what the
 * panels offer; `ask` begins the page's asking, and `next` lets it ask once more.
 */
async function answeredQuestion() {
  const h = harness();
  configureGM(h);
  await h.openCampaign('campaign', 'gm');
  const owner = { busy: false, held: false, panelReads: 0,
    offer: { action_id: 'roll', session_id: 'gm', automatic: true, available: true } };
  h.state.bridge.display_changes = async () => ({ epoch: 'e', campaign: 1, gated: 0, busy: owner.busy, held: owner.held });
  h.state.bridge.campaign_panels = async () => {
    owner.panelReads += 1;
    return { campaign_id: 'campaign', revision: 1, surfaces: [], response_action: owner.offer };
  };
  /** The pause before the next question to the owner. */
  const pause = (asking) => {
    const found = [...h.timers].filter(([key, { ms, repeats }]) =>
      !repeats && ms >= 500 && ms <= 5000 && !asking.before.has(key)).at(-1);
    assert.ok(found, 'the page asks again');
    return found;
  };
  return { h, owner, pause,
    story: () => h.node('chronology').dataset.chronologyHtml || '',
    ask() {
      const before = new Set(h.timers.keys());
      return { before, done: h.respondToPlayerAction('campaign', 'gm', 'roll') };
    },
    /** Lets that pause pass: the one now, or the one given. */
    async next(asking, paused = null) {
      await h.flush();
      const [id, timer] = paused || pause(asking);
      h.timers.delete(id);
      timer.fn();
      await h.flush();
    } };
}

test('the Game Master goes on from an answer as soon as Sylvia is free, with nothing typed', async () => {
  const { h, owner, ask, next } = await answeredQuestion();
  owner.busy = true;
  const reads = owner.panelReads;
  const asking = ask();
  await next(asking);
  await next(asking);
  assert.equal(h.calls.submissions.length, 0);
  assert.equal(owner.panelReads, reads, 'the panels are not read while they can say nothing certain');
  assert.match(h.node('session-status-text').textContent, /Game Master goes on in a moment/);
  owner.busy = false;
  owner.held = true;
  await next(asking);
  assert.equal(h.calls.submissions.length, 0, 'a reply that is not over yet is waited for');
  owner.held = false;
  owner.offer = { ...owner.offer, available: false };
  await next(asking);
  assert.equal(h.calls.submissions.length, 0);
  owner.offer = { ...owner.offer, available: true };
  await next(asking);
  assert.equal(h.calls.submissions.length, 1);
  const [command] = h.calls.submissions;
  assert.deepEqual([command.player_action_id, command.automatic_response, command.user_text], ['roll', true, '']);
  h.pending.get(command.attempt_id).resolve({ status: 'completed' });
  await asking.done;
  assert.equal(h.calls.submissions.length, 1);
});

test('the page says that the Game Master has not gone on, and Go on asks at once', async () => {
  const { h, owner, ask, next, story } = await answeredQuestion();
  owner.offer = { ...owner.offer, available: false };
  const asking = ask();
  for (let n = 0; n < 6 && !story().includes('data-action="go-on"'); n += 1) {
    assert.equal(h.calls.submissions.length, 0);
    await next(asking);
  }
  assert.match(story(), /Your action is saved, but the Game Master hasn’t gone on yet\./);
  assert.match(story(), /data-action="go-on">Go on</);
  // The buttons are the player's again, and the page still asks by itself.
  await asking.done;
  await next(asking);
  assert.equal(h.calls.submissions.length, 0);
  const pressed = h.goOnNow('gm');
  await h.flush();
  assert.equal(h.calls.submissions.length, 1);
  assert.equal(h.calls.submissions[0].player_action_id, 'roll');
  owner.offer = null;
  h.pending.get(h.calls.submissions[0].attempt_id).resolve({ status: 'completed' });
  await pressed;
  await h.renderDMSession('campaign', 'gm');
  assert.doesNotMatch(story(), /go-on/);
});

test('a request the owner did not take gives the player the button again', async () => {
  const { h, ask, story } = await answeredQuestion();
  const asking = ask();
  await h.flush();
  assert.equal(h.calls.submissions.length, 1);
  h.pending.get(h.calls.submissions[0].attempt_id)
    .reject(new Error('direct_action_in_progress: A player action is still resolving'));
  await asking.done;
  await h.flush();
  assert.match(story(), /data-action="go-on">Go on</);
  assert.equal(h.calls.submissions.length, 1, 'nothing is sent again by itself');
});

test('a typed message takes the place of the reply the page was still asking for', async () => {
  const { h, owner, ask, next, pause } = await answeredQuestion();
  owner.busy = true;
  const asking = ask();
  await next(asking);
  // The typed message's reply brings timers of its own.
  const paused = pause(asking);
  h.node('player-input').value = 'I go on.';
  const typed = h.submitInput('I go on.');
  await h.flush();
  assert.deepEqual(h.calls.submissions.map((command) => command.user_text), ['I go on.']);
  owner.busy = false;
  await next(asking, paused);
  await asking.done;
  h.pending.get(h.calls.submissions[0].attempt_id).resolve({ status: 'completed' });
  await typed;
  assert.equal(h.calls.submissions.length, 1);
});

/** A new window on a chat whose action was saved, and Sylvia closed before the Game Master was asked. */
async function openedWithReplyDue({ offer = {}, changes = {}, before = () => {} } = {}) {
  const h = harness(new Map(), { shippedDom: true });
  configureGM(h);
  const owner = { changes: { epoch: 'e', campaign: 1, gated: 0, busy: false, held: false, ...changes },
    offer: offer && { action_id: 'roll', session_id: 'gm', automatic: true, available: true, ...offer } };
  h.state.bridge.display_changes = async () => owner.changes;
  h.state.bridge.campaign_panels = async () => ({
    campaign_id: 'campaign', revision: 1, surfaces: [], response_action: owner.offer });
  before(h);
  await h.openCampaign('campaign', 'gm');
  await h.flush();
  return { h, owner, story: () => h.node('chronology').dataset.chronologyHtml || '' };
}

test('a chat opened with a reply still due shows Go on, and two quick presses ask for one reply', async () => {
  const { h, owner, story } = await openedWithReplyDue();
  assert.match(story(), /Your action is saved, but the Game Master hasn’t gone on yet\./);
  assert.match(story(), /data-action="go-on">Go on</);
  assert.equal(h.calls.submissions.length, 0, 'opening a chat asks for nothing by itself');
  const presses = [h.goOnNow('gm'), h.goOnNow('gm')];
  await h.flush();
  assert.equal(h.calls.submissions.length, 1);
  const [command] = h.calls.submissions;
  assert.deepEqual([command.player_action_id, command.automatic_response, command.user_text], ['roll', true, '']);
  assert.doesNotMatch(story(), /go-on/);
  owner.offer = null;
  h.pending.get(command.attempt_id).resolve({ status: 'completed' });
  await Promise.all(presses);
  await h.showHome();
  await h.openCampaign('campaign', 'gm');
  await h.flush();
  assert.doesNotMatch(story(), /go-on/);
  assert.equal(h.calls.submissions.length, 1);
});

test('a chat opened with no reply due shows no Go on', async () => {
  for (const [name, options] of Object.entries({
    'nothing is due': { offer: null },
    'the player asks for that reply themselves': { offer: { automatic: false } },
    'it belongs to another chat': { offer: { session_id: 'other' } },
    'the rules wait for an answer or the session is stopped': { offer: { available: false } },
  })) {
    const { h, story } = await openedWithReplyDue(options);
    assert.doesNotMatch(story(), /go-on/, name);
    assert.equal(h.calls.submissions.length, 0, name);
  }
});

test('a chat opened while Sylvia is at work shows Go on only when that is over', async () => {
  const { h, owner, story } = await openedWithReplyDue({ changes: { held: true } });
  assert.doesNotMatch(story(), /go-on/, 'a reply is running');
  const pass = async () => {
    for (const [id, timer] of [...h.timers].filter(([, { ms, repeats }]) => !repeats && ms === 500)) {
      h.timers.delete(id);
      timer.fn();
    }
    await h.flush();
  };
  await pass();
  assert.doesNotMatch(story(), /go-on/);
  owner.changes = { ...owner.changes, held: false };
  await pass();
  assert.match(story(), /data-action="go-on">Go on</);
  assert.equal(h.calls.submissions.length, 0);
});

test('a session resumed with a reply still due shows Go on', async () => {
  const { h, owner, story } = await openedWithReplyDue({ offer: { available: false } });
  assert.doesNotMatch(story(), /go-on/);
  h.state.bridge.campaign_index = async () => h.state.campaigns;
  h.state.bridge.resume_agent_session = async () => { owner.offer = { ...owner.offer, available: true }; };
  await h.resumeSelectedSession();
  await h.flush();
  assert.match(story(), /data-action="go-on">Go on</);
  assert.equal(h.calls.submissions.length, 0);
});

test('on-request actions wait for an explicit response without consuming typed input', async () => {
  const h = harness();
  configureGM(h);
  await h.openCampaign('campaign', 'gm');
  h.state.bridge.campaign_panels = async () => ({ response_action: {
    action_id: 'move', session_id: 'gm', automatic: false, available: true,
  }, surfaces: [] });
  await h.respondToPlayerAction('campaign', 'gm', 'move');
  assert.equal(h.calls.submissions.length, 0);
  h.node('player-input').value = 'A draft to send later';
  const response = h.submitInput('', { playerAction: {
    campaignId: 'campaign', sessionId: 'gm', actionId: 'move', automatic: false,
  } });
  const command = h.calls.submissions[0];
  assert.equal(command.automatic_response, false);
  h.pending.get(command.attempt_id).resolve({ status: 'completed' });
  await response;
  assert.equal(h.node('player-input').value, 'A draft to send later');
});

test('reopening a session uses the saved campaign name even when its snapshot title is older', async () => {
  const h = harness();
  configureGM(h);
  h.state.campaigns[0].display_name = 'PES Companion Return · Interview';
  await h.openCampaign('campaign', 'gm');
  assert.equal(h.node('session-title').textContent, 'PES Companion Return · Interview');
});

test('opening a saved campaign names the pending campaign before projections load', async () => {
  const h = harness();
  configureGM(h);
  const context = deferred();
  const projection = deferred();
  h.state.bridge.session_context = () => context.promise;
  h.state.bridge.player_projection = () => projection.promise;
  h.node('session-title').textContent = 'No campaign selected';
  h.node('chronology').innerHTML =
    '<div>No campaign open. Select or create a campaign from the sidebar.</div>';

  const opening = h.openCampaign('campaign', 'gm');
  await h.flush();

  assert.equal(h.node('session-title').textContent, 'Campaign');
  assert.equal(h.node('session-status-text').textContent, '');
  assert.match(h.node('chronology').dataset.chronologyHtml, /Opening Campaign…/);
  assert.doesNotMatch(h.node('chronology').dataset.chronologyHtml, /No campaign open/);

  context.resolve({ session: h.state.campaigns[0].sessions[0], messages: [] });
  projection.resolve([]);
  await opening;
  assert.equal(h.node('session-title').textContent, 'Campaign');
  assert.equal(h.node('session-status-text').textContent, '');
});

test('routine selected-campaign refresh keeps rendered chronology while owner replies are pending', async () => {
  const h = harness();
  configureGM(h);
  await h.openCampaign('campaign', 'gm');
  const existingHistory = '<article class="story-card">Existing history</article>';
  h.node('chronology').innerHTML = existingHistory;
  h.node('chronology').dataset.chronologyHtml = existingHistory;
  const context = deferred();
  const projection = deferred();
  h.state.bridge.session_context = () => context.promise;
  h.state.bridge.player_projection = () => projection.promise;

  const refreshing = h.refreshSelectedCampaign();
  await h.flush();

  assert.equal(h.node('chronology').dataset.chronologyHtml, existingHistory);
  assert.equal(h.node('session-status-text').textContent, '');

  context.resolve({ session: h.state.campaigns[0].sessions[0], messages: [] });
  projection.resolve([]);
  await refreshing;
});

test('chat appears while game controls load, then panels load once and input becomes available', async () => {
  const h = harness();
  configureGM(h);
  const projection = deferred(), panels = deferred();
  let panelRequests = 0;
  h.state.bridge.session_context = async () => ({ messages: [
    { kind: 'user', message_id: 'latest', content: { text: 'Saved player message' } },
  ] });
  h.state.bridge.player_projection = () => projection.promise;
  h.state.bridge.campaign_panels = () => { panelRequests++; return panels.promise; };
  const opening = h.openCampaign('campaign', 'gm');
  await h.flush();
  assert.match(h.node('chronology').dataset.chronologyHtml, /Saved player message/);
  assert.equal(h.node('send-btn').disabled, true);
  assert.match(h.node('ruleset-panels').innerHTML, /Loading game panels/);
  projection.resolve([]);
  panels.resolve({ campaign_id: 'campaign', ruleset_id: 'test', revision: 1, surfaces: [] });
  await opening;
  assert.equal(panelRequests, 1);
  assert.equal(h.node('send-btn').disabled, false);
});

test("a newer panel read that overtakes the opening's own is no failure, and the message box opens", async () => {
  const h = harness();
  configureGM(h);
  const reads = [];
  h.state.bridge.campaign_panels = () => { reads.push(deferred()); return reads.at(-1).promise; };
  const projection = { campaign_id: 'campaign', ruleset_id: 'test', revision: 1, surfaces: [] };
  const opening = h.openCampaign('campaign', 'gm');
  await h.flush();
  const newer = h.window.SylviaGamePanels.renderRulesetPanels('campaign', true);
  await h.flush();
  assert.equal(reads.length, 2);
  reads[1].resolve(projection);
  reads[0].resolve(projection);
  assert.equal(await newer, true);
  await opening;
  assert.doesNotMatch(h.node('campaign-loading-status').innerHTML, /could not be loaded/);
  assert.equal(h.node('send-btn').disabled, false);
});

for (const order of ['before', 'after'])
  test(`panels come back by themselves when the newer read fails ${order} the opening gives way to it`, async () => {
    const h = harness();
    configureGM(h);
    const projection = { campaign_id: 'campaign', ruleset_id: 'test', revision: 1, surfaces: [] };
    let read = async () => projection;
    h.state.bridge.campaign_panels = () => read();
    // Nothing moves in this campaign, so only the failed read itself can ask for the next one.
    h.state.bridge.display_changes = async () => ({ epoch: 7, campaign: 0, gated: 0, busy: false });
    await h.openCampaign('campaign', 'gm');
    await h.flush();
    const reads = [];
    read = () => { reads.push(deferred()); return reads.at(-1).promise; };
    const opening = h.openCampaign('campaign', 'gm');
    for (let n = 0; n < 5; n++) await h.flush();
    const newer = h.window.SylviaGamePanels.renderRulesetPanels('campaign', true);
    for (let n = 0; n < 5; n++) await h.flush();
    assert.equal(reads.length, 2);
    // The next two reads fail as well, and the one after them answers.
    let failures = 2;
    read = async () => { if (failures-- > 0) throw new Error('unavailable'); return projection; };
    const steps = [() => reads[1].reject(new Error('unavailable')), () => reads[0].resolve(projection)];
    for (const step of order === 'before' ? steps : steps.reverse()) {
      step();
      await h.flush();
    }
    assert.equal(await newer, false);
    await opening;
    assert.equal(h.node('send-btn').disabled, false);
    for (let n = 0; n < 8 && !h.state.panelProjection; n++) {
      for (const timer of [...h.timers.values()]) if (timer.ms === 500) timer.fn();
      for (let i = 0; i < 5; i++) await h.flush();
    }
    assert.equal(h.state.panelProjection?.revision, 1, 'the panels are drawn again');
    assert.equal(failures, -1, 'and are not read again after that');
  });

for (const refreshed of [false, true])
  test(`panels unread for ten seconds say so with Retry and come back by themselves (${refreshed ? 'refreshed' : 'opened'} chat)`, async () => {
    const h = harness();
    configureGM(h);
    const projection = { campaign_id: 'campaign', ruleset_id: 'test', revision: 1, surfaces: [] };
    let answers = true;
    let reads = 0;
    const answer = (value) => async () => { if (!answers) throw new Error('unavailable'); return value; };
    const panels = answer(projection);
    h.state.bridge.campaign_panels = () => { reads++; return panels(); };
    h.state.bridge.display_changes = answer({ epoch: 7, campaign: 0, gated: 0, busy: false });
    await h.openCampaign('campaign', 'gm');
    // Opening the open chat again only refreshes it, as after an action on the map.
    if (refreshed) await h.openCampaign('campaign', 'gm');
    assert.equal(Boolean(h.state.campaignOpening), !refreshed);
    const pass = async (ms) => {
      h.clock.ahead += ms;
      for (const timer of [...h.timers.values()]) if (timer.ms === 500) timer.fn();
      for (let n = 0; n < 5; n++) await h.flush();
    };
    const notice = h.node('campaign-loading-status');
    answers = false;
    assert.equal(await h.window.SylviaGamePanels.renderRulesetPanels('campaign', true), false);
    for (let n = 0; n < 5; n++) await h.flush();
    await pass(5000);
    assert.equal(notice.hidden, true, 'a short failure says nothing');
    await pass(5000);
    assert.equal(notice.hidden, false);
    assert.match(notice.innerHTML, /Some campaign data could not be loaded[\s\S]*Retry loading/);
    assert.equal(h.state.panelProjection.loading, 'error');
    const before = reads;
    await pass(500);
    assert.ok(reads > before, 'the reads go on behind the notice');
    answers = true;
    await pass(500);
    await pass(500);
    assert.equal(h.state.panelProjection.revision, 1);
    assert.equal(notice.hidden, true);
    assert.equal(h.node('send-btn').disabled, false);
  });

test('leaving while snapshot loads skips its remaining panel work and preserves the new selection', async () => {
  const h = harness();
  configureGM(h);
  const snapshot = deferred();
  let panelRequests = 0;
  const cancelled = [];
  h.state.bridge.cancel_display_load = async (id) => cancelled.push(id);
  h.state.bridge.snapshot = () => snapshot.promise;
  h.state.bridge.campaign_panels = async () => { panelRequests++; return { surfaces: [] }; };
  const opening = h.openCampaign('campaign', 'gm');
  const loadId = h.state.campaignOpening.id;
  await h.flush();
  await h.openBuilderChat('a');
  snapshot.resolve({ campaign_id: 'campaign', lifecycle: 'active', revision: 1 });
  await opening;
  assert.equal(panelRequests, 0);
  assert.deepEqual(cancelled, [loadId]);
  assert.deepEqual(h.calls.stop, []);
  assert.equal(h.state.activeSessionId, 'a');
  assert.match(h.node('chronology').dataset.chronologyHtml, /Answer a/);
  assert.equal(h.node('send-btn').disabled, false);
});

test('Builder departure replaces pending campaign history before its own read completes', async () => {
  const h = harness();
  configureGM(h);
  const campaign = deferred(), builder = deferred();
  h.state.bridge.session_context = (id) => id === 'gm' ? campaign.promise : builder.promise;
  const opening = h.openCampaign('campaign', 'gm');
  await h.flush();
  const switching = h.openBuilderChat('a');
  await h.flush();
  assert.match(h.node('chronology').dataset.chronologyHtml, /Opening Builder a/);
  assert.doesNotMatch(h.node('chronology').dataset.chronologyHtml, /Opening Campaign/);
  campaign.resolve({ messages: [] });
  await opening;
  assert.match(h.node('chronology').dataset.chronologyHtml, /Opening Builder a/);
  builder.resolve({ messages: [{ kind: 'user', message_id: 'new', content: { text: 'Builder history' } }] });
  await switching;
  assert.match(h.node('chronology').dataset.chronologyHtml, /Builder history/);
});

test('failed Builder opening gives a history retry instead of keeping its loading placeholder', async () => {
  const h = harness();
  const retry = element();
  h.node('chronology').querySelector = (selector) =>
    selector === '[data-retry-builder-history]' ? retry : null;
  h.state.bridge.session_context = async () => { throw new Error('unavailable'); };
  await h.openBuilderChat('a');
  assert.match(h.node('chronology').dataset.chronologyHtml, /Saved history could not be loaded/);
  assert.match(h.node('chronology').dataset.chronologyHtml, /Retry loading/);
  assert.doesNotMatch(h.node('chronology').dataset.chronologyHtml, /Opening Builder/);
  h.state.bridge.session_context = async () => ({ messages: [
    { kind: 'user', message_id: 'recovered', content: { text: 'Recovered saved history' } },
  ] });
  retry.dispatchEvent({ type: 'click' });
  await h.flush();
  assert.match(h.node('chronology').dataset.chronologyHtml, /Recovered saved history/);
  assert.equal(h.calls.submissions.length, 0);
});

test('failed player projection keeps saved chat and offers a display retry without claiming ready', async () => {
  const h = harness();
  configureGM(h);
  const context = deferred();
  const projection = deferred();
  h.state.bridge.session_context = () => context.promise;
  h.state.bridge.player_projection = () => projection.promise;

  const opening = h.openCampaign('campaign', 'gm');
  await h.flush();
  assert.match(h.node('chronology').dataset.chronologyHtml, /Opening Campaign…/);

  context.resolve({ session: h.state.campaigns[0].sessions[0], messages: [
    { kind: 'user', message_id: 'saved', content: { text: 'Keep my saved message' } },
  ] });
  projection.reject(new Error('projection unavailable'));
  await opening;

  assert.doesNotMatch(h.node('chronology').dataset.chronologyHtml, /Opening Campaign…/);
  assert.match(h.node('chronology').dataset.chronologyHtml, /Keep my saved message/);
  assert.match(h.node('campaign-loading-status').innerHTML, /Retry loading/);
  assert.doesNotMatch(h.node('chronology').dataset.chronologyHtml, /The DM is ready/);
  assert.match(h.node('campaign-loading-status').innerHTML, /could not be loaded/);
  assert.equal(h.node('session-status-text').textContent, '');
  assert.equal(h.node('send-btn').disabled, true);
});

test('stopped GM accepts replacement input while preserving its saved continuation basis', async () => {
  const h = harness();
  configureGM(h);
  await h.openCampaign('campaign', 'gm');
  const running = h.submitInput('Attack the guard');
  const original = h.calls.submissions[0];
  h.state.bridge.interrupt_stream = async () => {
    h.state.bridge.player_projection = async () => [{ kind: 'retry', safe_payload: {
      failed_attempt_id: original.attempt_id, interruption_id: 'stopped-turn',
      saved_changes: true, can_redirect: true,
    } }];
    h.pending.get(original.attempt_id).resolve({ interruption: { interruption_id: 'stopped-turn' } });
  };
  await h.stop();
  await running;
  assert.equal(h.node('player-input').disabled, false);
  assert.equal(h.node('send-btn').disabled, false);
  h.node('ooc-input').value = 'Keep it brief';
  const redirecting = h.submitInput('');
  assert.equal(h.calls.submissions.length, 2);
  const replacement = h.calls.submissions[1];
  assert.equal(replacement.redirect_interruption_id, 'stopped-turn');
  assert.equal(replacement.ooc_text, 'Keep it brief');
  h.state.bridge.player_projection = async () => [];
  h.pending.get(replacement.attempt_id).resolve({ status: 'completed' });
  await redirecting;
  assert.equal(h.state.sessionActivities.get('gm').retryBasis, null);
});

test('Stop answers at once and holds the story still until the stop is saved', async () => {
  const h = harness();
  configureGM(h);
  const changes = { epoch: 7, messages: 0, campaign: 0, gated: 0, held: false,
    live: { run: { active: 'a' }, activity_progress: null, context_status_hint: null, provisional: [] } };
  const words = ['The door gives way.'];
  let ending = [];
  h.state.bridge.session_history_page = async () => ({ latest_sequence: 1 + words.length + ending.length, messages: [
    { sequence: 1, message_id: 'user-1', kind: 'user', content: { text: 'I shoulder the door.' } },
    ...words.map((text, index) => ({ sequence: 2 + index, message_id: `beat-${index}`, kind: 'canonical_reference',
      canonical_sequence: 1 + index, content: { event_type: 'talk', safe_payload: { text } } })),
    ...ending] });
  h.state.bridge.player_projection_page = async () => ending.length ? [{ kind: 'retry', safe_payload: {
    failed_attempt_id: ending[0].content.attempt_id, interruption_id: 'stopped', saved_changes: true } }] : [];
  h.state.bridge.campaign_panels = async () => ({ campaign_id: 'campaign', revision: 1, surfaces: [] });
  h.state.bridge.display_changes = async () => structuredClone(changes);
  // The save that Stop waits for is held until `saved` settles.
  const saved = deferred();
  const presses = [];
  h.state.bridge.interrupt_stream = (...args) => { presses.push(args); return saved.promise; };
  await h.openCampaign('campaign', 'gm');
  const running = h.submitInput('I shoulder the door.');
  await h.flush();
  const story = () => h.node('chronology').dataset.chronologyHtml;
  const activity = h.state.sessionActivities.get('gm');
  const poll = async () => {
    changes.messages++;
    h.timers.get(activity.projectionTimer).fn();
    for (let n = 0; n < 20 && (n === 0 || activity.projectionPollBusy); n++) await h.flush();
  };
  await poll();
  assert.match(story(), /The door gives way/);
  // A read is under way when Stop is pressed, and comes back with more of the reply.
  const late = deferred();
  const read = h.state.bridge.display_changes;
  h.state.bridge.display_changes = async () => { await late.promise; return read(); };
  h.timers.get(activity.projectionTimer).fn();
  await h.flush();

  const stopping = h.stop();
  await h.flush();
  assert.equal(h.node('stop-btn').disabled, true, 'the press is answered at once');
  assert.match(h.node('session-status-text').textContent, /Stopping/);
  await h.stop();
  assert.equal(presses.length, 1, 'a second press sends nothing');
  words.push('Beyond it, something breathes.');
  changes.messages++;
  late.resolve();
  for (let n = 0; n < 20 && activity.projectionPollBusy; n++) await h.flush();
  await poll();
  await poll();
  assert.doesNotMatch(story(), /something breathes/, 'the reply grows no further');
  assert.doesNotMatch(story(), /You stopped this reply/, 'nothing is called saved before it is');

  const attempt = h.calls.submissions[0].attempt_id;
  ending = [{ sequence: 4, message_id: 'terminal', kind: 'evidence', content: { kind: 'session_attempt_terminal',
    attempt_id: attempt, status: 'interrupted', failure_category: 'user_cancelled' } }];
  saved.resolve();
  h.pending.get(attempt).resolve({ interruption: { interruption_id: 'stopped' } });
  await stopping;
  await running;
  assert.match(story(), /something breathes[\s\S]*You stopped this reply\. Everything up to here is saved\./);
  assert.equal(activity.phase, 'stopped');
  assert.equal(h.node('player-input').disabled, false);
});

test('sending past a failed GM turn asks to Retry it or discard it and send', async () => {
  const h = harness();
  configureGM(h);
  h.state.bridge.player_projection = async () => [{ kind: 'retry', safe_payload: {
    failed_attempt_id: 'failed', interruption_id: 'failed-turn', saved_changes: false, can_redirect: false,
  } }];
  await h.openCampaign('campaign', 'gm');
  assert.equal(h.node('send-btn').disabled, false);
  await h.submitInput('I walk away');
  assert.equal(h.calls.submissions.length, 0, 'nothing is sent before the player chooses');
  const html = h.node('chronology').dataset.chronologyHtml;
  assert.match(html, /Your message is waiting/);
  assert.match(html, /data-action="manual-retry"/);
  assert.match(html, /data-action="discard-and-send"[^>]*>Discard and send/);
  const sending = h.submitInput('I walk away', { discardInterruption: true });
  assert.equal(h.calls.submissions.length, 1);
  const sent = h.calls.submissions[0];
  assert.equal(sent.redirect_interruption_id, 'failed-turn');
  assert.equal(sent.discard_interruption, true);
  h.state.bridge.player_projection = async () => [];
  h.pending.get(sent.attempt_id).resolve({ status: 'completed' });
  await sending;
  assert.equal(h.state.sessionActivities.get('gm').retryBasis, null);
});

test('every kind of provider failure says why the turn ended and what to do', () => {
  const h = harness();
  const source = fs.readFileSync(path.join(__dirname, '../crates/sylvia-provider/src/error.rs'), 'utf8');
  const names = source.match(/impl ErrorCategory \{[^]*?\n\}/)[0].match(/=> "(\w+)"/g).map((name) => name.slice(4, -1));
  assert.ok(names.includes('auth_failure') && names.length >= 7, String(names));
  const plain = h.retryCardContent({}, 'interruption', null).message;
  // What the player is told of a full window is the owner's own; the box adds nothing to it.
  const { message: full } = h.retryCardContent({ failure_category: 'context_overflow' }, 'interruption', null);
  assert.equal(full, plain);
  for (const failure_category of names.filter((name) => name !== 'context_overflow')) {
    const { message, buttons } = h.retryCardContent({ failure_category }, 'interruption', null);
    assert.ok(message.startsWith(`${plain} `) && /[Rr]etry/.test(message.slice(plain.length)), failure_category);
    assert.match(buttons, /data-action="manual-retry"/);
    assert.equal(buttons.includes('open-connection-settings'), failure_category === 'auth_failure', failure_category);
  }
});

test('a refused connection is named in the owner’s words, and its button opens it', () => {
  const h = harness();
  const says = 'ChatGPT refused this sign-in. Sign in again in Settings, then retry. Saved work is kept.';
  const payload = { failure_category: 'auth_failure', sign_in: { provider_id: 'chatgpt_subscription', says } };
  const { message, buttons } = h.retryCardContent(payload, 'interruption', null);
  assert.ok(message.endsWith(` ${says}`), message);
  assert.match(buttons, /data-action="open-connection-settings" data-provider-id="chatgpt_subscription"/);
});

test('a refused request is told in the owner’s words, without a button for the connection', () => {
  const h = harness();
  const says = 'The service refused this request: its content check stopped it. Reword your message. Saved work is kept.';
  const payload = { failure_category: 'invalid_request', request_refused: { says } };
  const { message, buttons } = h.retryCardContent(payload, 'interruption', null);
  assert.ok(message.endsWith(` ${says}`), message);
  assert.match(buttons, /data-action="manual-retry"/);
  assert.doesNotMatch(buttons, /open-connection-settings/);
});

test('a limit that may be used-up credits says what else to check, after the usual words', () => {
  const h = harness();
  const said = (more) => h.retryCardContent({ failure_category: 'rate_limit', ...more }, 'interruption', null).message;
  const also_check = 'If it keeps happening, check the plan and credits on the account with the provider.';
  assert.equal(said({ also_check }), `${said({})} ${also_check}`);
});

test('a turn that a service asked to wait for names the service and how long, not its ID', () => {
  const h = harness();
  h.state.modelChoices = [{ provider_id: 'prov-internal-id', provider_name: 'Example Cloud', model_id: 'm' }];
  const said = (more) => h.retryCardContent(
    { failure_category: 'rate_limit', asked_to_wait: { provider_id: 'prov-internal-id', ...more } }, 'interruption', null).message;
  for (const wait of ['about 1 minute', 'about 61 minutes', 'about 24 hours'])
    assert.ok(said({ wait }).endsWith(
      ` Example Cloud asked for a wait of ${wait}. Try again later, or choose another model.`), said({ wait }));
  const gone = said({ wait: 'about 2 hours', provider_id: 'removed-internal-id' });
  assert.match(gone, / The model provider asked for a wait of about 2 hours\./);
  assert.doesNotMatch(gone, /internal-id/);
  assert.match(said({ wait: 'about 2 hours', also_check: 'Check the plan.' }), /another model\. Check the plan\.$/);
});

test('a used-up allowance says when it resets, on the player’s clock', () => {
  const h = harness();
  const said = (resets_at) => h.retryCardContent(
    { failure_category: 'rate_limit', allowance_used: { resets_at } }, 'interruption', null).message;
  const now = Math.floor(Date.now() / 1000);
  const days = now + 3 * 86_400;
  const day = new Date(days * 1000).toLocaleString(undefined, { weekday: 'long' });
  assert.match(said(days), new RegExp(`used up\\. It resets on .*${day}.*\\. Retry then, or choose another model`));
  assert.match(said(now + 60), /It resets (at|on) .*\d/);
  assert.match(said(now - 60), /It should have reset by now, so you can retry\./);
  assert.match(said(null), /didn’t say when it resets; your account page with the provider can show it\./);
  for (const at of [days, now - 60, null]) assert.doesNotMatch(said(at), /Wait a little|Invalid Date|undefined|null/);
});

test('a GM turn that stopped to ask the player offers Keep trying or Stop here, naming the mistake', async () => {
  const h = harness();
  configureGM(h);
  h.state.bridge.player_projection = async () => [{ kind: 'retry', safe_payload: {
    failed_attempt_id: 'failed', interruption_id: 'asked-turn', saved_changes: true, can_redirect: false,
    failure_category: 'provider_turn_needs_player', mistake: 'ruleset_failure',
  } }];
  await h.openCampaign('campaign', 'gm');
  let html = h.node('chronology').dataset.chronologyHtml;
  assert.match(html, /3 mistakes in a row, the last time because the Ruleset could not complete its tool call/);
  assert.doesNotMatch(html, /rules rejected/);
  assert.match(html, /data-action="manual-retry"[^>]*>Keep trying/);
  assert.match(html, /data-action="leave-interrupted-turn"[^>]*>Stop here/);
  // Stop here: the card says so, and the next message continues the game without asking.
  h.state.sessionActivities.get('gm').interruptChoice = { kind: 'left', interruptionId: 'asked-turn' };
  await h.openCampaign('campaign', 'gm');
  html = h.node('chronology').dataset.chronologyHtml;
  assert.match(html, /Stopped here\. Everything already saved stays saved\./);
  const sending = h.submitInput('I try the door instead');
  assert.equal(h.calls.submissions.length, 1);
  assert.equal(h.calls.submissions[0].discard_interruption, true);
  assert.equal(h.calls.submissions[0].redirect_interruption_id, 'asked-turn');
  h.state.bridge.player_projection = async () => [];
  h.pending.get(h.calls.submissions[0].attempt_id).resolve({ status: 'completed' });
  await sending;
});

test('reasoning stays unavailable while a campaign has no selected session projection', () => {
  const h = harness(new Map(), { shippedDom: true });
  h.state.activeSessionId = undefined;
  h.state.sessionReasoning = null;
  assert.doesNotThrow(() => h.renderReasoningPicker());
  assert.equal(h.node('chat-reasoning-btn').disabled, true);
  assert.equal(h.node('chat-reasoning-btn').textContent, 'Reasoning unavailable');
});

test('GM input and retry stay with the campaign while another Builder works', async () => {
  const h = harness();
  configureGM(h);
  await h.openCampaign('campaign', 'gm');
  const turn = h.submitInput('Search the room');
  // While the GM works, Stop replaces Send and the box stays open to queue a message (G22).
  assert.equal(h.node('send-btn').hidden, true);
  assert.equal(h.node('player-input').disabled, false);
  await h.openBuilderChat('a');
  assert.equal(h.node('send-btn').disabled, false);
  const building = h.submitInput('Create a character');
  const gmCommand = h.calls.submissions[0];
  h.pending.get(gmCommand.attempt_id).resolve({ interruption: { interruption_id: 'interruption' } });
  await turn;
  assert.equal(h.node('stop-btn').disabled, false);
  assert.equal(h.state.sessionActivities.get('a').phase, 'working');
  h.state.bridge.player_projection = async () => [{ kind: 'retry', safe_payload: {
    failed_attempt_id: gmCommand.attempt_id, interruption_id: 'interruption', saved_changes: true,
  } }];
  await h.openCampaign('campaign', 'gm');
  // The interrupted turn leaves the box open: sending asks on its card first.
  assert.equal(h.node('send-btn').disabled, false);
  assert.match(h.node('chronology').dataset.chronologyHtml, /data-action="manual-retry"/);
  const retryWait = deferred();
  let retryArgs;
  h.state.bridge.manual_retry_session = (...args) => { retryArgs = args; return retryWait.promise; };
  const retrying = h.retry();
  assert.equal(h.node('send-btn').hidden, true);
  await h.openBuilderChat('a');
  retryWait.resolve({ status: 'completed' });
  await retrying;
  assert.equal(retryArgs[0], 'gm');
  assert.equal(retryArgs[1], 'interruption');
  assert.equal(h.state.activeSessionId, 'a');
  assert.equal(h.node('stop-btn').disabled, false);
  assert.equal(h.state.sessionActivities.get('a').phase, 'working');
  h.pending.get(h.calls.submissions[1].attempt_id).resolve({ status: 'completed' });
  await building;
});

test('a campaign opening with no narration yet shows the Game Master starting, not a ready DM', async () => {
  const h = harness();
  configureGM(h);
  const interview = { session_id: 'interview', role: 'builder', status: 'active', provider_id: 'test', model_id: 'test' };
  h.state.campaigns[0].sessions.push(interview);
  h.state.modelChoices = [{ provider_id: 'test', model_id: 'test' }];
  h.node('chat-model-choice').value = '0';
  const opening = deferred();
  h.state.bridge.finalize_campaign_construction = async () => ({
    handoff: { dm_session_id: 'gm', resulting_campaign_revision: 2 },
    dm_attempt_id: 'attempt-campaign-start-test', dm_turn_id: 'turn', plan: { plan_revision: 1 } });
  h.state.bridge.start_dm_session = () => opening.promise;
  h.state.bridge.session_history_page = async () => ({ messages: [], latest_sequence: 0 });
  await h.openCampaign('campaign', 'interview');
  const starting = h.finalizeSelectedConstruction();
  await h.flush();
  assert.equal(h.node('builder-input-options').hidden, true);
  await h.renderDMSession('campaign', 'gm');
  const html = h.node('chronology').dataset.chronologyHtml;
  assert.match(html, /<summary>GM activity[^]*>Starting<\/span>/);
  assert.doesNotMatch(html, /The DM is ready/);
  opening.resolve({ status: 'completed' });
  await starting;
  assert.doesNotMatch(h.node('session-status-text').textContent, /admitted|revision/);
});

test('an interrupted campaign opening says the campaign is saved and offers a retry', () => {
  const h = harness();
  const card = h.retryCardContent({ recovery_kind: 'opening' }, 'interruption', null);
  assert.equal(card.message, 'Campaign opening narration was interrupted. The campaign is saved; retry the opening.');
  assert.match(card.buttons, /data-action="manual-retry">Manual Retry</);
});

for (const exit of ['Home', 'another chat']) {
  test(`leaving a guided Interview for ${exit} puts its form back on the page, hidden`, async () => {
    const h = harness();
    configureGM(h);
    const panel = h.node('construction-panel');
    const home = { children: [], insertBefore(child) { this.children.push(child); child.parentElement = this; } };
    h.state.constructionPanelHome = home;
    h.node('chronology').appendChild(panel);
    panel.hidden = false;
    if (exit === 'Home') h.showHome();
    else await h.openCampaign('campaign', 'gm');
    assert.equal(panel.parentElement, home);
    assert.equal(panel.hidden, true);
  });
}

test('campaign opening continues in its GM session after navigation to Builder', async () => {
  const h = harness();
  configureGM(h);
  const interview = { session_id: 'interview', role: 'builder', status: 'active', provider_id: 'test', model_id: 'test' };
  h.state.campaigns[0].sessions.push(interview);
  h.state.modelChoices = [{ provider_id: 'test', model_id: 'test' }];
  h.node('chat-model-choice').value = '0';
  const handoff = deferred(), opening = deferred();
  h.state.bridge.finalize_campaign_construction = () => handoff.promise;
  let openingArgs;
  h.state.bridge.start_dm_session = (...args) => { openingArgs = args; return opening.promise; };
  await h.openCampaign('campaign', 'interview');
  const starting = h.finalizeSelectedConstruction();
  await h.flush();
  await h.openBuilderChat('b');
  handoff.resolve({ handoff: { dm_session_id: 'gm', resulting_campaign_revision: 2 },
    dm_attempt_id: 'attempt-campaign-start-test', dm_turn_id: 'turn', plan: { plan_revision: 1 } });
  await h.flush();
  assert.deepEqual(openingArgs, ['campaign', 'gm', 'turn']);
  assert.equal(h.state.activeSessionId, 'b');
  assert.equal(h.state.sessionActivities.get('gm').phase, 'working');
  assert.equal(h.node('send-btn').disabled, false);
  h.node('player-input').value = 'My draft';
  opening.resolve({ status: 'completed' });
  await starting;
  assert.equal(h.state.activeSessionId, 'b');
  assert.equal(h.node('player-input').value, 'My draft');
  assert.equal(h.state.sessionActivities.get('gm').phase, 'completed');
  // The next interview hands off as well, with no model guidance go-ahead, and the
  // handoff control is usable again afterwards.
  const next = [];
  h.state.bridge.finalize_campaign_construction = async (...args) => { next.push(args); throw new Error('stop'); };
  await h.openCampaign('campaign', 'interview');
  await h.finalizeSelectedConstruction();
  assert.equal(next.length, 1);
  assert.equal(next[0].length, 4, 'campaign, provider, model and the chosen start');
  assert.equal(h.node('finalize-construction-btn').disabled, false);
});

test('a failed snapshot from an earlier campaign cannot clear the selected Builder', async () => {
  const h = harness();
  configureGM(h);
  const snapshot = deferred();
  h.state.bridge.snapshot = () => snapshot.promise;
  const opening = h.openCampaign('campaign', 'gm');
  await h.flush();
  await h.openBuilderChat('b');
  snapshot.reject(new Error('not available'));
  await opening;
  assert.equal(h.node('session-title').textContent, 'Builder b');
  assert.equal(h.node('session-status-text').textContent, '');
  assert.equal(h.node('send-btn').disabled, false);
});

test('an application-started Builder targets its saved chat even after the player navigates away', async () => {
  const h = harness();
  await h.openBuilderChat('b');
  h.node('player-input').value = 'Unsent in b';
  const starting = h.submitInput('', { builderStart: true, builderSessionId: 'a' });
  assert.equal(h.calls.submissions[0].session_id, 'a');
  assert.equal(h.calls.submissions[0].builder_start, true);
  assert.equal(h.calls.submissions[0].user_text, '');
  assert.equal(h.state.activeSessionId, 'b');
  assert.equal(h.node('send-btn').disabled, false);
  assert.equal(h.node('stop-btn').disabled, true);
  h.pending.get(h.calls.submissions[0].attempt_id).resolve({ status: 'completed' });
  await starting;
  assert.equal(h.node('player-input').value, 'Unsent in b');
});

test('GM and Builder reload use their own reconnect transports and attachment identities', async () => {
  const storage = new Map([['sylvia-gm-disconnected-stream', JSON.stringify({ version: 2, streams: [
    { campaign_id: 'campaign', session_id: 'gm', session_role: 'dm', stream_owner_id: 'campaign',
      attempt_id: 'gm-attempt', acknowledged_sequence: 17, attachment_generation: 6 },
    { campaign_id: null, session_id: 'a', session_role: 'builder', stream_owner_id: 'a',
      attempt_id: 'builder-attempt', acknowledged_sequence: 0, attachment_generation: null },
  ] })]]);
  const h = harness(storage);
  configureGM(h);
  h.state.bridge.narration_attempt_status = async () => ({ status: 'active' });
  h.state.bridge.reconnect_stream = async (...args) => {
    h.calls.reconnect.push(args); return { attachment_generation: 7 };
  };
  await h.restoreDisconnectedStream();
  assert.ok(h.calls.reconnect.some((args) => args.join(',') === 'campaign,gm-attempt,17,6'));
  assert.ok(h.calls.reconnect.some((args) => args[0] === 'a' && args[1] === 'builder-attempt' && args[2] === null));
  assert.equal(h.state.sessionActivities.size, 2);
  assert.equal(h.state.activeSessionId, null);
});

test('the previous single-stream reload hint still restores its original chat', async () => {
  const h = harness(new Map([['sylvia-gm-disconnected-stream', JSON.stringify({
    campaign_id: null, session_id: 'a', session_role: 'builder', stream_owner_id: 'a',
    attempt_id: 'previous-attempt', acknowledged_sequence: 0, attachment_generation: 4,
  })]]));
  await h.restoreDisconnectedStream();
  assert.deepEqual(h.calls.reconnect[0], ['a', 'previous-attempt', 4]);
  assert.equal(h.state.activeSessionId, null);
  assert.equal(JSON.parse(h.storage.get('sylvia-gm-disconnected-stream')).version, 2);
});

test('reopening an unfinished Builder shows retained work and an interruption notice', async () => {
  const h = harness();
  h.state.bridge.session_context = async () => ({
    activity: { attempt_id: 'lost', status: 'interrupted' },
    messages: [
      { message_id: 'input', kind: 'user', content: { text: 'Create a scout', attempt_id: 'lost' } },
      { message_id: 'saved', kind: 'talk', content: { text: 'The first section is saved.' } },
    ],
  });
  await h.openBuilderChat('a');
  assert.equal(h.state.sessionActivities.get('a').phase, 'interrupted');
  assert.equal(h.node('send-btn').disabled, false);
  assert.equal(h.node('stop-btn').disabled, true);
  assert.match(h.node('chronology').dataset.chronologyHtml, /The first section is saved/);
  assert.match(h.node('chronology').dataset.chronologyHtml, /previous response did not finish/);
  assert.match(h.node('session-status-text').textContent, /interrupted/);
  assert.equal(h.calls.submissions.length, 0);
});

test('saved completion metadata stays out of conversation cards', async () => {
  const h = harness();
  h.state.bridge.session_context = async () => ({
    activity: { attempt_id: 'finished', status: 'completed' },
    messages: [
      { message_id: 'talk', kind: 'talk', content: { text: 'Character ready.' } },
      { message_id: 'terminal', kind: 'evidence', content: {
        kind: 'builder_attempt_terminal', status: 'completed', attempt_id: 'finished',
      } },
    ],
  });
  await h.openBuilderChat('a');
  assert.equal(h.state.sessionActivities.get('a').phase, 'completed');
  assert.match(h.node('chronology').dataset.chronologyHtml, /Character ready/);
  assert.doesNotMatch(h.node('chronology').dataset.chronologyHtml, /builder_attempt_terminal|Interrupted/);
});

test('a saved Builder step limit explains continuation without exposing an error payload', async () => {
  const h = harness();
  h.state.bridge.session_context = async () => ({
    activity: { attempt_id: 'limited', status: 'interrupted' },
    messages: [{ message_id: 'terminal', kind: 'evidence', content: {
      kind: 'builder_attempt_terminal', status: 'interrupted', attempt_id: 'limited',
      reason_code: 'tool_limit', error: 'private provider detail',
    } }],
  });
  await h.openBuilderChat('a');
  assert.match(h.node('chronology').dataset.chronologyHtml, /work limit after automatic continuation/);
  assert.match(h.node('chronology').dataset.chronologyHtml, /Saved work is retained/);
  assert.doesNotMatch(h.node('chronology').dataset.chronologyHtml, /private provider detail/);
  assert.equal(h.node('send-btn').disabled, false);
  assert.equal(h.calls.submissions.length, 0);
});

const builderStop = (reason_code, later = []) => async () => ({
  activity: { attempt_id: 'failed', status: 'interrupted' },
  messages: [{ message_id: 'terminal', kind: 'evidence', content: {
    kind: 'builder_attempt_terminal', status: 'interrupted', attempt_id: 'failed',
    reason_code, error: 'private provider detail',
  } }, ...later],
});

test('a Builder turn that kept failing asks to keep trying or stop here, and Keep trying sends Builder its message', async () => {
  const h = harness();
  h.state.bridge.session_context = builderStop('repeated_tool_failure');
  await h.openBuilderChat('a');
  let html = h.node('chronology').dataset.chronologyHtml;
  assert.match(html, /Builder kept hitting the same tool failure\. Everything already saved stays saved\. Keep trying, or stop here\?/);
  assert.match(html, /data-action="builder-keep-trying" data-message="Keep trying, with a different approach\."[^>]*>Keep trying/);
  assert.match(html, /data-action="builder-stop-here" data-attempt-id="failed"[^>]*>Stop here/);
  assert.doesNotMatch(html, /private provider detail/);
  assert.equal(h.node('send-btn').disabled, false);
  assert.equal(h.calls.submissions.length, 0, 'nothing is sent until the player chooses');

  const keep = h.makeElement();
  keep.dataset = { action: 'builder-keep-trying', message: 'Keep trying, with a different approach.' };
  const container = h.makeElement();
  container.querySelectorAll = (selector) => selector === '[data-action="builder-keep-trying"]' ? [keep] : [];
  h.wireBuilderStopCard(container, h.state.sessionActivities.get('a'), null);
  keep.dispatchEvent({ type: 'click' });
  await h.flush();
  assert.equal(h.calls.submissions.length, 1);
  assert.equal(h.calls.submissions[0].user_text, 'Keep trying, with a different approach.');
});

test('Stop here closes the Builder question and leaves the message box open', async () => {
  const h = harness();
  h.state.bridge.session_context = builderStop('repeated_step');
  await h.openBuilderChat('a');
  assert.match(h.node('chronology').dataset.chronologyHtml, /kept repeating the same step without making progress/);
  h.state.sessionActivities.get('a').builderStoppedAttemptId = 'failed';
  await h.openBuilderChat('a');
  const html = h.node('chronology').dataset.chronologyHtml;
  assert.match(html, /Stopped here\. Everything already saved stays saved\. Your next message continues the work\./);
  assert.doesNotMatch(html, /builder-keep-trying|builder-stop-here/);
  assert.equal(h.node('send-btn').disabled, false);
  assert.equal(h.calls.submissions.length, 0);
});

test('the Builder limit stops ask at the limit, and an older stop only explains', async () => {
  const h = harness();
  for (const [reason, said, keep] of [
    ['output_limit', /kept reaching the model(?:'|&#39;)s response limit/, 'Keep going, in smaller steps.'],
    ['provider_paused', /web search kept pausing/, 'Keep going.'],
  ]) {
    h.state.bridge.session_context = builderStop(reason);
    await h.openBuilderChat('a');
    const html = h.node('chronology').dataset.chronologyHtml;
    assert.match(html, said);
    assert.match(html, new RegExp(`data-message="${keep.replaceAll('.', '\\.')}"`));
  }
  h.state.bridge.session_context = builderStop('repeated_step', [
    { message_id: 'later', kind: 'user', content: { text: 'Try the other file.' } },
  ]);
  await h.openBuilderChat('a');
  const html = h.node('chronology').dataset.chronologyHtml;
  assert.match(html, /kept repeating the same step/);
  assert.doesNotMatch(html, /builder-keep-trying|Keep trying, or stop here/);
});

for(const reason_code of ['required_reference_unavailable','repeated_reference_failure']){
  test(`${reason_code} stops with source-specific recovery and never auto-submits`,async()=>{
    const h=harness();
    h.state.bridge.session_context=async()=>({
      activity:{attempt_id:'source-failed',status:'interrupted'},
      messages:[{message_id:'terminal',kind:'evidence',content:{
        kind:'builder_attempt_terminal',status:'interrupted',attempt_id:'source-failed',reason_code,
        error:'PRIVATE SOURCE DETAIL',
      }}],
    });
    await h.openBuilderChat('a');
    const html=h.node('chronology').dataset.chronologyHtml;
    assert.match(html,/selected source|same source/i);
    assert.match(html,/Saved work is retained/);
    assert.match(html,/before continuing/);
    assert.doesNotMatch(html,/PRIVATE SOURCE DETAIL|Send a message when you are ready/);
    assert.equal(h.node('send-btn').disabled,false);
    assert.equal(h.calls.submissions.length,0);
  });
}

test('a migrated independent Builder chat does not render Campaign return actions', async () => {
  const h = harness();
  h.state.bridge.session_context = async () => ({
    session: { session_id: 'a', role: 'builder', campaign_id: null },
    messages: [
      { message_id: 'old-link', kind: 'evidence', content: {
        kind: 'creation_subflow_link', campaign_id: 'old-campaign',
        parent_session_id: 'old-interview', purpose: 'player_character',
      } },
      { message_id: 'independent-launch', kind: 'evidence', content: {
        kind: 'builder_launch_context', purpose: 'player_character',
      } },
      { message_id: 'talk', kind: 'talk', content: { text: 'Character work retained.' } },
    ],
  });

  await h.openBuilderChat('a');

  assert.equal(h.state.activeCreationSubflow, null);
  assert.match(h.node('chronology').dataset.chronologyHtml, /Character work retained/);
  assert.doesNotMatch(h.node('chronology').dataset.chronologyHtml, /Use in Campaign|Return Without Using/);
});

test('reconnect reads the saved stopped outcome rather than calling it completed', async () => {
  const h = harness(new Map([['sylvia-gm-disconnected-stream', JSON.stringify({
    campaign_id: null, session_id: 'a', session_role: 'builder', stream_owner_id: 'a',
    attempt_id: 'stopped', acknowledged_sequence: 0, attachment_generation: 1,
  })]]));
  h.state.bridge.reconnect_provider_stream = async () => { throw new Error('No live lease'); };
  h.state.bridge.provider_stream_status = async () => ({ status: 'stopped' });
  await h.restoreDisconnectedStream();
  await h.flush();
  assert.equal(h.state.sessionActivities.get('a').phase, 'stopped');
  assert.equal(h.storage.has('sylvia-gm-disconnected-stream'), false);
  assert.equal(h.timers.size, 0);
});


test('renaming a Builder chat retains its target when navigation occurs before the save completes', async () => {
  const h = harness();
  const saved = deferred();
  const requests = [];
  h.answerDialog = (html, value) => {
    assert.match(html, /Chat name/);
    assert.equal(value, 'Builder a');
    return { value: 'My character' };
  };
  h.state.bridge.rename_builder_chat = (sessionId, name) => {
    requests.push([sessionId, name]);
    return saved.promise;
  };
  await h.openBuilderChat('a');
  const renaming = h.renameBuilderChat('a');
  await h.openBuilderChat('b');
  h.state.builderChats[0].display_name = 'My character';
  saved.resolve(h.state.builderChats[0]);
  await renaming;
  assert.deepEqual(requests, [['a', 'My character']]);
  assert.equal(h.node('session-title').textContent, 'Builder b');
  assert.match(h.node('builder-chat-rail').innerHTML, /My character/);
  assert.equal(h.state.activeSessionId, 'b');
});

test('deleting an independent chat clears only its draft and preserves later navigation', async () => {
  const h = harness();
  const deletion = deferred();
  const calls = [];
  h.answerDialog = () => ({ value: 'DELETE' });
  h.state.bridge.delete_builder_chat = (...args) => { calls.push(args); return deletion.promise; };
  await h.openBuilderChat('a');
  h.node('player-input').value = 'Discard this unfinished input';
  const removing = h.deleteBuilderChat('a');
  await h.flush(); // The confirmation dialog is answered before the player can type again.
  await h.submitInput('Cannot submit while deleting');
  assert.equal(h.calls.submissions.length, 0);
  await h.openBuilderChat('b');
  h.node('player-input').value = 'Keep this input';
  deletion.resolve({session: {session_id: 'a'}});
  await removing;
  assert.deepEqual(calls, [['a', 'permanently delete a']]);
  assert.equal(h.state.activeSessionId, 'b');
  assert.equal(h.node('session-title').textContent, 'Builder b');
  assert.equal(h.node('player-input').value, 'Keep this input');
  assert.equal(h.state.sessionDrafts.has('a'), false);
  assert.equal(h.state.sessionActivities.has('a'), false);
  assert.equal(h.state.builderChats.length, 1);
});

test('deletion requires confirmation and a cleanup failure leaves the chat available for retry', async () => {
  const h = harness();
  let calls = 0;
  h.answerDialog = () => ({ confirm: false });
  h.state.bridge.delete_builder_chat = async () => { calls++; throw new Error('Files could not be removed'); };
  await h.openBuilderChat('a');
  await h.deleteBuilderChat('a');
  assert.equal(calls, 0);
  // Confirm stays disabled until the exact word is typed.
  h.answerDialog = () => ({ value: 'delete' });
  await h.deleteBuilderChat('a');
  assert.equal(calls, 0);
  h.answerDialog = () => ({ value: 'DELETE' });
  await h.deleteBuilderChat('a');
  assert.equal(calls, 1);
  assert.equal(h.state.activeSessionId, 'a');
  assert.equal(h.state.builderChats.length, 2);
  assert.equal(h.state.deletingBuilderChats.has('a'), false);
  assert.match(h.node('session-status-text').textContent, /Chat deletion failed/);
  h.state.bridge.delete_builder_chat = async () => ({session: {session_id: 'a'}});
  await h.deleteBuilderChat('a');
  assert.equal(h.state.activeSessionId, null);
  assert.equal(h.state.view, 'home');
  assert.equal(h.state.builderChats.length, 1);
});

test('a working Builder cannot be deleted through its chat control', async () => {
  const h = harness();
  h.answerDialog = () => ({ value: 'DELETE' });
  h.state.bridge.delete_builder_chat = async () => { throw new Error('Must not delete'); };
  await h.openBuilderChat('a');
  const work = h.submitInput('Build a character');
  await h.flush();
  await h.deleteBuilderChat('a');
  assert.equal(h.dialogs.length, 0);
  const attempt = h.calls.submissions[0].attempt_id;
  h.pending.get(attempt).resolve({status: 'completed'});
  await work;
});

test('library deletion requires confirmation and a late result does not repaint navigation', async () => {
  const h = harness();
  const item = {
    kind: 'companion', id: 'participant-111111111111111111111111-2222222222222222',
    name: 'Synthetic Companion', content_sha256: 'a'.repeat(64), reusable: true,
  };
  let calls = 0;
  h.state.bridge.delete_reusable_library_entry = async () => { calls++; return {deleted: true}; };
  h.state.bridge.campaign_creation_catalog = async () => [];
  h.answerDialog = () => ({ confirm: false });
  await h.deleteReusableLibraryEntry(item);
  assert.equal(calls, 0);
  assert.match(h.dialogs[0], /Permanently delete the saved Companion “Synthetic Companion”/);

  const deletion = deferred();
  h.answerDialog = () => ({});
  h.state.bridge.delete_reusable_library_entry = (command) => {
    calls++;
    assert.equal(command.confirmation, `permanently delete ${item.id}`);
    return deletion.promise;
  };
  h.node('construction-panel').hidden = false;
  h.node('session-status-text').textContent = 'Campaign setup';
  const request = h.deleteReusableLibraryEntry(item);
  h.node('construction-panel').hidden = true;
  h.node('session-status-text').textContent = 'Builder ready';
  deletion.resolve({deleted: true});
  await request;
  assert.equal(calls, 1);
  assert.equal(h.node('session-status-text').textContent, 'Builder ready');
});

test('navigating away keeps renewing the original Builder attachment generation', async () => {
  const h = harness();
  await h.openBuilderChat('a');
  const pending = h.submitInput('Continue the Companion');
  await h.flush();
  const activity = h.state.sessionActivities.get('a');
  assert.equal(activity.attachmentGeneration, 1);
  const heartbeatTimer = activity.heartbeatTimer;

  await h.openBuilderChat('b');
  assert.equal(h.timers.has(heartbeatTimer), true);
  h.timers.get(heartbeatTimer).fn();
  await h.flush();
  h.timers.get(heartbeatTimer).fn();
  await h.flush();

  assert.deepEqual(h.calls.heartbeat.map((call) => [call[0], call[2]]), [
    ['a', null], ['a', 1], ['a', 1],
  ]);
  assert.equal(h.state.sessionActivities.get('a').phase, 'working');
  h.pending.get(h.calls.submissions[0].attempt_id).resolve({ status: 'completed' });
  await pending;
});

test('a claimed Builder heartbeat reconnects during owner disconnect grace', async () => {
  const h = harness();
  let heartbeatCount = 0;
  h.state.bridge.provider_stream_heartbeat = async (...args) => {
    h.calls.heartbeat.push(args);
    heartbeatCount += 1;
    if (heartbeatCount === 2) throw new Error('Provider stream is disconnected');
    return { attachment_generation: heartbeatCount === 1 ? 1 : 2 };
  };
  const pending = h.submitInput('Continue the Companion', {
    builderStart: true, builderSessionId: 'a',
  });
  await h.flush();
  const activity = h.state.sessionActivities.get('a');
  const timer = activity.heartbeatTimer;
  assert.equal(activity.attachmentGeneration, 1);

  h.timers.get(timer).fn();
  await h.flush();

  assert.deepEqual(h.calls.reconnect, [['a', h.calls.submissions[0].attempt_id, 1]]);
  assert.equal(activity.attachmentGeneration, 2);
  h.timers.get(timer).fn();
  await h.flush();
  assert.deepEqual(h.calls.heartbeat.at(-1), ['a', activity.attemptId, 2]);
  assert.equal(activity.phase, 'working');
  h.pending.get(h.calls.submissions[0].attempt_id).resolve({ status: 'completed' });
  await pending;
});

// Every status line a session shows, in order, so a brief "Reconnecting…" cannot hide.
function recordStatusLines(h) {
  const node = h.node('session-status-text');
  const shown = [];
  let text = node.textContent;
  Object.defineProperty(node, 'textContent', {
    configurable: true, get: () => text, set: (value) => { text = value; shown.push(value); },
  });
  return shown;
}

test('a Builder heartbeat before admission and after the end shows no reconnect state (#785)', async () => {
  const h = harness();
  await h.openBuilderChat('a');
  const shown = recordStatusLines(h);
  const answers = [
    { status: 'pending' },
    { attachment_deadline: 15, attachment_generation: 1 },
    { status: 'ended', outcome: 'completed' },
  ];
  h.state.bridge.provider_stream_heartbeat = async (...args) => {
    h.calls.heartbeat.push(args); return answers.shift();
  };
  const running = h.submitInput('Continue the Companion');
  await h.flush();
  const activity = h.state.sessionActivities.get('a');
  const timer = activity.heartbeatTimer;
  // The first beat raced admission: pending, so no generation yet and no reconnect.
  assert.equal(activity.attachmentGeneration, null);
  h.timers.get(timer).fn();
  await h.flush();
  assert.equal(activity.attachmentGeneration, 1);
  // The attempt ended before its request's reply arrived: the beat stops, nothing reconnects.
  h.timers.get(timer).fn();
  await h.flush();
  assert.equal(activity.heartbeatTimer, null);
  assert.equal(h.timers.has(timer), false);
  assert.equal(activity.phase, 'working');
  assert.deepEqual(h.calls.heartbeat.map((call) => call[2]), [null, null, 1]);
  assert.deepEqual(h.calls.reconnect, []);
  h.pending.get(activity.attemptId).resolve({ status: 'completed' });
  await running;
  assert.equal(activity.phase, 'completed');
  assert.deepEqual(shown.filter((line) => /Reconnect/.test(line)), []);
});

test('a GM heartbeat and reconnect after the end show no reconnect state (#785)', async () => {
  const h = harness();
  configureGM(h);
  await h.openCampaign('campaign', 'gm');
  const shown = recordStatusLines(h);
  let ended = false;
  h.state.bridge.stream_heartbeat = async (...args) => {
    h.calls.heartbeat.push(args);
    return ended ? { status: 'ended', outcome: 'completed' } : { attachment_deadline: 15, attachment_generation: 3 };
  };
  h.state.bridge.reconnect_stream = async (...args) => {
    h.calls.reconnect.push(args); return { status: 'ended', outcome: 'completed' };
  };
  const running = h.submitInput('Open the gate.');
  await h.flush();
  const activity = h.state.sessionActivities.get('gm');
  assert.equal(activity.attachmentGeneration, 3);
  const timer = activity.heartbeatTimer;
  // Returning to the page reconnects; the attempt has already ended, so nothing is reattached.
  ended = true;
  assert.equal(await h.reconnect(activity.attemptId, activity.acknowledgedSequence,
    activity.attachmentGeneration, activity), null);
  assert.deepEqual(h.calls.reconnect, [['campaign', activity.attemptId, 0, 3]]);
  assert.equal(activity.attachmentGeneration, 3);
  h.timers.get(timer).fn();
  await h.flush();
  assert.equal(activity.heartbeatTimer, null);
  assert.equal(h.calls.reconnect.length, 1, 'an ended beat does not reconnect');
  assert.equal(activity.phase, 'working');
  h.pending.get(activity.attemptId).resolve({ status: 'completed' });
  await running;
  assert.equal(activity.phase, 'completed');
  assert.deepEqual(shown.filter((line) => /Reconnect/.test(line)), []);
});

// Saved queue snapshots exactly as the owner records them, for the Story outcome regressions.
function queueSnapshot(status, steps, extra = {}) {
  return { kind: 'action_sequence', sequence_id: 'queue-1', session_id: 'gm', campaign_id: 'campaign',
    status, error: null, steps, ...extra };
}
function queueStep(label, status, extra = {}) {
  return { step_id: `step-${label}`, operation_id: `op-${label}`, actor: 'vesper', actor_name: 'Vesper',
    label, status, error: null, receipt: status === 'committed' ? { action_id: `op-${label}`, status: 'committed' } : null,
    ...extra };
}
function storyHistory(h, snapshots) {
  const messages = snapshots.map((content, index) => ({ sequence: index + 1,
    message_id: `queue-1-${index + 1}`, kind: 'evidence', content }));
  h.state.bridge.session_history_page = async () => ({ messages, latest_sequence: messages.length });
}

// The desktop invoke rejects with the owner's "code: message" string rather than an Error object.
for (const [uncertain, nativeString] of [[false, false], [true, false], [false, true]]) {
  test(`committed queue action stays saved when its narration request ${uncertain ? 'is unconfirmed'
    : nativeString ? 'is refused through the desktop bridge' : 'is refused'}`, async () => {
    const h = harness();
    configureGM(h);
    storyHistory(h, [
      queueSnapshot('ready', [queueStep('Aim', 'pending')]),
      queueSnapshot('running', [queueStep('Aim', 'executing')]),
      queueSnapshot('running', [queueStep('Aim', 'committed')]),
      queueSnapshot('completed', [queueStep('Aim', 'committed')], { committed_action_ids: ['op-Aim'] }),
    ]);
    await h.openCampaign('campaign', 'gm');
    const narration = h.submitInput('', { playerAction: { campaignId: 'campaign', sessionId: 'gm',
      actionId: 'op-Aim', automatic: false } });
    const command = h.calls.submissions[0];
    assert.equal(command.player_action_id, 'op-Aim');
    h.pending.get(command.attempt_id).reject(uncertain
      ? Object.assign(new Error('The local connection was interrupted.'), { code: 'outcome_unknown' })
      : nativeString ? 'command_rejected: Agent session provider is not configured'
        : new Error('Agent session provider is not configured'));
    await narration;
    await h.flush();
    const html = h.node('chronology').dataset.chronologyHtml;
    assert.equal((html.match(/Action saved/g) || []).length, 1);
    assert.match(html, /Vesper · Aim/);
    assert.match(html, uncertain ? /Narration request unconfirmed/ : /Narration unavailable · Agent session provider is not configured/);
    assert.doesNotMatch(html, /command_rejected/);
    assert.match(html, /was not repeated/);
    assert.doesNotMatch(html, /could not complete|Try again|manual-retry|Awaiting confirmation|Not done/);
    assert.doesNotMatch(h.node('session-status-text').textContent, /Session request rejected/);
    assert.equal(h.calls.submissions.length, 1, 'narration is never retried silently');
  });
}

test('a reply cut off after some of its words is never said to have written nothing', async () => {
  const h = harness();
  configureGM(h);
  const sequence = queueSnapshot('completed', [queueStep('Aim', 'committed')], { committed_action_ids: ['op-Aim'] });
  storyHistory(h, [sequence]);
  await h.openCampaign('campaign', 'gm');
  const narration = h.submitInput('', { playerAction: { campaignId: 'campaign', sessionId: 'gm',
    actionId: 'op-Aim', automatic: false } });
  const attempt = h.calls.submissions[0].attempt_id;
  const words = { text: 'The arrow flies.' };
  h.state.bridge.session_history_page = async () => ({ latest_sequence: 2, messages: [
    { sequence: 1, message_id: 'queue-1-1', kind: 'evidence', content: sequence },
    { sequence: 2, message_id: 'talk-1', kind: 'canonical_reference', canonical_sequence: 7,
      content: { event_type: 'talk', safe_payload: words } }] });
  h.state.bridge.player_projection = async () => [
    { kind: 'talk', sequence: 7, attempt_id: attempt, text: words.text, safe_payload: words }];
  h.pending.get(attempt).reject(new Error('The reply was cut off'));
  await narration;
  await h.flush();
  const html = h.node('chronology').dataset.chronologyHtml;
  assert.match(html, /The arrow flies\./);
  assert.match(html, /Action saved/);
  assert.doesNotMatch(html, /Narration unavailable|No narration was written/);
});

test('Builder without a configured model explains itself in Models, not in the open campaign chat', async () => {
  const h = harness();
  configureGM(h);
  h.state.builderChats = [];
  let creates = 0;
  h.state.bridge.create_builder_chat = async () => { creates += 1; };
  await h.openCampaign('campaign', 'gm');
  h.node('player-input').value = 'Keep this unsent action';
  const scrolled = [];
  h.node('models-action-status').scrollIntoView = (options) => scrolled.push(options);
  h.openBuilderMode();
  await h.flush();
  assert.equal(h.node('settings-overlay').hidden, false);
  assert.equal(h.node('settings-panel-models').hidden, false);
  assert.match(h.node('models-action-status').textContent, /Configure a provider before starting Builder/);
  // Narrow Settings is one tall scroll; the refusal sits below the fold unless it is brought into view.
  assert.equal(JSON.stringify(scrolled), '[{"block":"nearest"}]');
  // That scroll must not carry into the next Settings tab, which starts at its own top.
  h.node('settings-content-test').scrollTop = 70;
  h.showSettingsTab('dictation');
  assert.equal(h.node('settings-content-test').scrollTop, 0);
  assert.equal(creates, 0, 'no Builder session is created without a model');
  h.closeSettings();
  assert.doesNotMatch(h.node('session-status-text').textContent, /Configure a provider/,
    'the refusal does not stay in the campaign status line after Settings closes');
  assert.equal(h.state.activeSessionId, 'gm');
  assert.equal(h.node('player-input').value, 'Keep this unsent action');
  assert.equal(h.calls.submissions.length, 0);
});

test('a rules refusal shows the owner reason, saves nothing and invites no blind retry', async () => {
  const h = harness();
  configureGM(h);
  const reason = 'This actor is already in that stance.';
  storyHistory(h, [
    queueSnapshot('ready', [queueStep('Stand', 'pending')]),
    queueSnapshot('failed', [queueStep('Stand', 'pending', { error: reason })], { error: reason }),
    queueSnapshot('ready', []),
  ]);
  await h.openCampaign('campaign', 'gm');
  const html = h.node('chronology').dataset.chronologyHtml;
  assert.match(html, /Not done/);
  assert.match(html, /Vesper · Stand/);
  assert.match(html, /This character is already in that stance\./);
  assert.match(html, /This step was not saved/);
  assert.doesNotMatch(html, /Action saved|could not complete|Try again|Awaiting confirmation/);
});

test('a choice outside an action’s declared limits is refused in player words, not schema words', async () => {
  const h = harness();
  configureGM(h);
  // The owner's refusal for Help on a creature beyond the distance its schema allows.
  const reason = 'Tool parameters do not match the exposed operation schema';
  storyHistory(h, [
    queueSnapshot('ready', [queueStep('Help', 'pending')]),
    queueSnapshot('failed', [queueStep('Help', 'pending', { error: reason })], { error: reason }),
    queueSnapshot('ready', []),
  ]);
  await h.openCampaign('campaign', 'gm');
  const html = h.node('chronology').dataset.chronologyHtml;
  assert.match(html, /Vesper · Help/);
  assert.match(html, /This action can’t be used on that target from where you are\. This step was not saved\./);
  assert.doesNotMatch(html, /schema|Tool parameters/);
});

test('a committed prefix and a later refusal are reported once each, in owner words', async () => {
  const h = harness();
  configureGM(h);
  // Mirrors the real SRD-Lite queue: the second melee attack is refused once the Action is spent.
  const reason = 'Panel mechanic is unavailable';
  storyHistory(h, [
    queueSnapshot('ready', [queueStep('Melee', 'pending'), queueStep('Again', 'pending')]),
    queueSnapshot('running', [queueStep('Melee', 'executing'), queueStep('Again', 'pending')]),
    queueSnapshot('running', [queueStep('Melee', 'committed'), queueStep('Again', 'pending')]),
    queueSnapshot('failed', [queueStep('Melee', 'committed'), queueStep('Again', 'pending', { error: reason })],
      { error: reason }),
  ]);
  await h.openCampaign('campaign', 'gm');
  const html = h.node('chronology').dataset.chronologyHtml;
  assert.equal((html.match(/Action saved/g) || []).length, 1);
  assert.match(html, /Vesper · Melee/);
  assert.equal((html.match(/Not done/g) || []).length, 1);
  assert.match(html, /Vesper · Again/);
  assert.match(html, /This action isn’t available at this point in play\. This step was not saved\./);
  assert.doesNotMatch(html, /Panel mechanic/);
  assert.doesNotMatch(html, /Awaiting confirmation|could not complete|Try again/);
});

test('an unconfirmed queued send is shown as unconfirmed, not success or failure', async () => {
  const h = harness();
  configureGM(h);
  storyHistory(h, [
    queueSnapshot('ready', [queueStep('Aim', 'pending')]),
    queueSnapshot('running', [queueStep('Aim', 'executing')]),
  ]);
  await h.openCampaign('campaign', 'gm');
  const html = h.node('chronology').dataset.chronologyHtml;
  assert.match(html, /Awaiting confirmation/);
  assert.match(html, /Vesper · Aim/);
  assert.match(html, /has not been sent again/);
  assert.doesNotMatch(html, /Action saved|Not done|could not complete|Try again/);
  assert.equal(h.calls.submissions.length, 0);
});


for (const navigateAway of [false, true]) {
  test(`prepared campaign opening failure repaints terminal activity without changing navigation (${navigateAway})`, async () => {
    const h = harness();
    configureGM(h);
    let ended = false;
    const input = { sequence: 1, message_id: 'opening-input', kind: 'user',
      content: { text: 'Begin this prepared adventure.', attempt_id: 'ready-opening' } };
    h.state.bridge.session_context = async (id) => id !== 'gm'
      ? ({ messages: [{ message_id: 'answer-a', kind: 'talk', content: { text: 'Answer a' } }] })
      : ({ messages: [input], activity_progress: {
      attempt_id: 'ready-opening', basis_message_id: 'opening-input', phase: 'working', elapsed_ms: 2000,
    } });
    h.state.bridge.session_history_page = async (id) => id !== 'gm'
      ? ({ latest_sequence: 1, messages: [{ sequence: 1, message_id: 'answer-a', kind: 'talk', content: { text: 'Answer a' } }] })
      : ({ latest_sequence: ended ? 2 : 1,
      messages: [input, ...(ended ? [{ sequence: 2, message_id: 'opening-ended', kind: 'evidence',
        content: { kind: 'session_attempt_terminal', attempt_id: 'ready-opening',
          status: 'interrupted', failure_category: 'provider_error' } }] : [])] });
    h.state.bridge.player_projection_page = async () => [];
    const response = deferred();
    h.state.bridge.start_dm_session = () => response.promise;
    const opening = h.openReadyCampaign({ campaign_id: 'campaign', dm_session_id: 'gm',
      dm_attempt_id: 'ready-opening', dm_turn_id: 'turn' });
    // The start reads the level-up offers first; this campaign has none, so the opening follows.
    await h.flush();
    await h.flush();
    // The opening has a live activity row before its provider request fails.
    await h.window.SylviaGMFrontend.renderPlayerProjection('campaign', 'gm');
    assert.match(h.node('chronology').dataset.chronologyHtml, /data-activity-phase="queued"/);
    if (navigateAway) await h.openBuilderChat('a');
    ended = true;
    response.reject(Error('Synthetic context capacity failure'));
    await opening;
    assert.equal(h.state.sessionActivities.get('gm').phase, 'interrupted');
    const html = h.node('chronology').dataset.chronologyHtml;
    if (navigateAway) {
      assert.equal(h.state.activeSessionId, 'a');
      assert.match(html, /Answer a/);
      assert.doesNotMatch(html, /Begin this prepared adventure/);
    } else {
      assert.match(html, /data-activity-phase="failed"/);
      assert.doesNotMatch(html, /data-activity-phase="working"/);
      assert.match(h.node('session-status-text').textContent, /opening was interrupted/i);
    }
  });
}

test('a late campaign index read never replaces a newer one, and a failed read keeps the list', async () => {
  const h = harness();
  const reads = [];
  h.state.bridge.campaign_index = () => { const read = deferred(); reads.push(read); return read.promise; };
  const older = h.refreshCampaignIndex();
  const newer = h.refreshCampaignIndex();
  const fresh = [{ campaign_id: 'fresh', lifecycle: 'active', display_name: 'Fresh' }];
  reads[1].resolve(fresh);
  await h.flush();
  reads[0].resolve([{ campaign_id: 'stale', lifecycle: 'active', display_name: 'Stale' }]);
  await Promise.all([older, newer]);
  assert.equal(h.state.campaigns, fresh);
  assert.equal(h.state.campaignIndexStatus, 'ready');
  h.state.bridge.campaign_index = async () => { throw new Error('index unavailable'); };
  await h.refreshCampaignIndex();
  assert.equal(h.state.campaignIndexStatus, 'error');
  assert.equal(h.state.campaigns, fresh);
});

test('navigation refreshes never overlap, and a finished or failed one frees the next', async () => {
  const h = harness();
  const reads = [];
  h.state.bridge.campaign_index = () => { const read = deferred(); reads.push(read); return read.promise; };
  const first = h.refreshNavigationIndexes();
  const overlapping = h.refreshNavigationIndexes();
  await h.flush();
  assert.equal(reads.length, 1);
  reads.forEach(read => read.resolve([]));
  await Promise.all([first, overlapping]);
  h.state.bridge.builder_chat_index = async () => { throw new Error('chat index unavailable'); };
  const second = h.refreshNavigationIndexes();
  await h.flush();
  assert.equal(reads.length, 2);
  reads[1].resolve([]);
  await second;
  const third = h.refreshNavigationIndexes();
  await h.flush();
  assert.equal(reads.length, 3);
  reads[2].resolve([]);
  await third;
});

for (const indexStatus of ['loading', 'error']) {
  test(`campaign index ${indexStatus} is distinct from an empty library and can recover`, async () => {
    const h = harness();
    h.state.campaignIndexStatus = indexStatus;
    const retained = [{campaign_id: 'retained', lifecycle: 'active', display_name: 'Retained'}];
    h.state.campaigns = retained;
    h.renderHome();
    assert.doesNotMatch(h.node('campaign-shelves').innerHTML, /No ongoing campaigns yet/);
    assert.match(h.node('campaign-shelves').innerHTML,
      indexStatus === 'loading' ? /Loading campaigns/ : /Campaign list could not be loaded/);
    assert.equal(h.state.campaigns, retained);
    if (indexStatus === 'error') {
      h.state.bridge = {campaign_index: async () => []};
      h.node('campaign-index-retry-btn').dispatchEvent({type: 'click'});
      await new Promise(resolve => setImmediate(resolve));
      assert.equal(h.state.campaignIndexStatus, 'ready');
      assert.match(h.node('campaign-shelves').innerHTML, /No ongoing campaigns yet/);
    }
  });
}

test('the chat offers no next-reply-only model or effort (Daniel, 2 Dec 2026)', () => {
  const html = require('node:fs').readFileSync(require('node:path').resolve(__dirname, '../src-tauri/frontend/app.html'), 'utf8');
  assert.doesNotMatch(html, /data-chat-model-mode="once"/);
  assert.doesNotMatch(html, /chat-reasoning-once/);
  assert.doesNotMatch(html, /next reply only/i);
});

// G22: a message sent while the GM works waits for the turn's end instead of being refused.
async function queuedBehindATurn() {
  const h = harness();
  configureGM(h);
  await h.openCampaign('campaign', 'gm');
  const turn = h.submitInput('Search the room');
  for (const text of ['Then I leave', 'and lock the door']) {
    h.node('player-input').value = text;
    await h.submitInput(text);
  }
  return { h, turn, first: h.calls.submissions[0] };
}

test('a GM message sent during a turn queues and is sent to its session when the turn completes', async () => {
  const { h, turn, first } = await queuedBehindATurn();
  assert.equal(h.calls.submissions.length, 1, 'nothing is sent while the turn runs');
  assert.equal(h.node('player-input').value, '');
  assert.equal(h.node('composer-queued').hidden, false);
  assert.equal(h.node('composer-queued-text').textContent, 'Then I leave\n\nand lock the door');
  assert.equal(h.node('session-status-text').textContent, 'Message queued · it is sent when this turn ends');
  // The player moves to a Builder chat; the queued message still goes to the GM session.
  await h.openBuilderChat('a');
  h.pending.get(first.attempt_id).resolve({ status: 'completed' });
  await turn;
  await h.flush();
  assert.equal(h.calls.submissions.length, 2);
  const queued = h.calls.submissions[1];
  assert.equal(queued.session_id, 'gm');
  assert.equal(queued.turn_id, 'turn');
  assert.equal(queued.user_text, 'Then I leave\n\nand lock the door');
  assert.equal(h.state.sessionActivities.get('gm').queuedSend, null);
  assert.equal(h.state.activeSessionId, 'a');
  h.pending.get(queued.attempt_id).resolve({ status: 'completed' });
  await h.flush();
});

for (const ending of ['interrupted', 'stopped']) {
  test(`a queued GM message goes back to the message box when the turn is ${ending}`, async () => {
    const { h, turn, first } = await queuedBehindATurn();
    h.node('player-input').value = 'typed since';
    if (ending === 'stopped') {
      const stopping = h.stop();
      await h.flush();
      h.pending.get(first.attempt_id).resolve({ status: 'stopped' });
      await stopping;
    } else {
      h.pending.get(first.attempt_id).resolve({ interruption: { interruption_id: 'interruption' } });
    }
    await turn;
    await h.flush();
    assert.equal(h.calls.submissions.length, 1, 'the player decides what to send next');
    assert.equal(h.node('player-input').value, 'Then I leave\n\nand lock the door\n\ntyped since');
    assert.equal(h.node('composer-queued').hidden, true);
    assert.equal(h.node('session-status-text').textContent, 'Your queued message is back in the message box');
  });
}

test('Edit takes a queued GM message back into the message box', async () => {
  const { h, turn, first } = await queuedBehindATurn();
  h.editQueuedSend();
  assert.equal(h.node('player-input').value, 'Then I leave\n\nand lock the door');
  assert.equal(h.node('composer-queued').hidden, true);
  h.pending.get(first.attempt_id).resolve({ status: 'completed' });
  await turn;
  await h.flush();
  assert.equal(h.calls.submissions.length, 1);
});

test('a GM message sent while queued actions save is sent when they finish (G23)', async () => {
  const h = harness();
  configureGM(h);
  await h.openCampaign('campaign', 'gm');
  const lane = { tail: Promise.resolve(), flushing: false, operations: new Map(), pending: 1 };
  h.window.SylviaActionQueue.sequenceLanes.set(JSON.stringify(['campaign', 'gm']), lane);
  h.node('player-input').value = 'I wait by the door';
  await h.submitInput('I wait by the door');
  assert.equal(h.calls.submissions.length, 0);
  assert.equal(h.node('session-status-text').textContent, 'Message queued · it is sent when the queued actions finish');
  h.window.SylviaPlayLoop.releaseQueuedSend('gm');
  await h.flush();
  assert.equal(h.calls.submissions.length, 0, 'not while the actions still save');
  lane.pending = 0;
  h.window.SylviaPlayLoop.releaseQueuedSend('gm');
  await h.flush();
  assert.equal(h.calls.submissions.length, 1);
  assert.equal(h.calls.submissions[0].user_text, 'I wait by the door');
  h.pending.get(h.calls.submissions[0].attempt_id).resolve({ status: 'completed' });
  await h.flush();
});

// A message queued after an interrupted turn's card was already showing, while the saved action that
// ended in it still finishes, asks Retry or send like a message sent then. One queued before the
// interruption comes back to the message box (the test above, for a turn that ends interrupted).
test('a GM message queued behind a finishing saved action after its interruption showed asks Retry or send', async () => {
  const h = harness();
  configureGM(h);
  h.state.bridge.player_projection = async () => [{ kind: 'retry', safe_payload: {
    failed_attempt_id: 'failed', interruption_id: 'wolf-turn', saved_changes: true, can_redirect: false,
    failure_category: 'provider_turn_needs_player', mistake: 'ruleset_failure',
  } }];
  await h.openCampaign('campaign', 'gm');
  const activity = h.state.sessionActivities.get('gm');
  assert.equal(activity.retryBasis?.interruption_id, 'wolf-turn');
  // The failed narration left the activity interrupted; the saved End turn's lane still finishes.
  activity.phase = 'interrupted';
  const lane = { tail: Promise.resolve(), flushing: false, operations: new Map(), pending: 1 };
  h.window.SylviaActionQueue.sequenceLanes.set(JSON.stringify(['campaign', 'gm']), lane);
  h.node('player-input').value = 'I catch my breath.';
  await h.submitInput('I catch my breath.');
  assert.equal(h.calls.submissions.length, 0);
  assert.equal(h.node('session-status-text').textContent, 'Message queued · it is sent when the queued actions finish');
  lane.pending = 0;
  h.window.SylviaPlayLoop.releaseQueuedSend('gm');
  await h.flush();
  assert.equal(h.calls.submissions.length, 0, 'nothing is sent before the player chooses');
  assert.deepEqual({ ...activity.interruptChoice }, { kind: 'held', text: 'I catch my breath.' });
  assert.equal(h.node('session-status-text').textContent, 'Retry the interrupted turn, or discard it and send your message.');
  assert.match(h.node('chronology').dataset.chronologyHtml, /data-action="discard-and-send"/);
  assert.equal(h.node('player-input').value, '', 'the message is not handed back');
  // A message queued before any interruption still comes back after one.
  activity.interruptChoice = null;
  lane.pending = 1;
  activity.retryBasis = null;
  h.node('player-input').value = 'Then I rest';
  await h.submitInput('Then I rest');
  activity.retryBasis = { interruption_id: 'wolf-turn', can_redirect: false };
  lane.pending = 0;
  h.window.SylviaPlayLoop.releaseQueuedSend('gm');
  await h.flush();
  assert.equal(h.calls.submissions.length, 0);
  assert.equal(h.node('player-input').value, 'Then I rest');
  assert.equal(h.node('session-status-text').textContent, 'Your queued message is back in the message box');
});

// The read gate keeps only the newest projection read: a read that started earlier and resolves
// after a newer one never replaces the newer page, so the idle polls after it redraw the newer one.
test('an older projection read resolving last does not replace the newer page', async () => {
  const h = harness();
  configureGM(h);
  const changes = { epoch: 7, messages: 0, campaign: 0, gated: 0, held: false,
    live: { run: { active: 'a' }, activity_progress: null, context_status_hint: null, provisional: [] } };
  // The projection page titles the card, so the story shows which page it was drawn from.
  const card = (/** @type {string} */ title) => ({ status: 'committed',
    result: { status: 'committed', result_card: { version: 1, title, summary: [], details: [], actions: [] } } });
  /** @type {{ promise: Promise<void>, resolve: Function } | null} */
  let historyHold = null;
  h.state.bridge.session_history_page = async () => {
    const wait = historyHold;
    historyHold = null;
    if (wait) await wait.promise;
    return { latest_sequence: 1, messages: [
      { sequence: 1, message_id: 'card-1', kind: 'canonical_reference', canonical_sequence: 1,
        content: { event_type: 'tool_result', safe_payload: card('first page marker') } },
    ] };
  };
  // Each projection read takes the next planned page, and waits if that plan says so.
  /** @type {{ page: string, wait?: Promise<void> }[]} */
  let plans = [];
  h.state.bridge.player_projection_page = async () => {
    const plan = plans.shift() || { page: 'first page marker' };
    if (plan.wait) await plan.wait;
    return [{ kind: 'tool_card', sequence: 1, safe_payload: card(plan.page) }];
  };
  h.state.bridge.campaign_panels = async () => ({ campaign_id: 'campaign', revision: 1, surfaces: [] });
  h.state.bridge.display_changes = async () => structuredClone(changes);
  await h.openCampaign('campaign', 'gm');
  const running = h.submitInput('Open the gate.');
  await h.flush();
  const activity = h.state.sessionActivities.get('gm');
  const poll = async () => {
    h.timers.get(activity.projectionTimer).fn();
    for (let n = 0; n < 20 && (n === 0 || activity.projectionPollBusy); n++) await h.flush();
    assert.equal(activity.projectionPollBusy, false, 'the poll finished');
  };
  await poll();
  // A render outside the poll and the poll after a change share one history read, then each
  // starts a projection read: the render's first, which resolves last with the older page.
  const history = deferred();
  historyHold = history;
  const late = deferred();
  plans = [{ page: 'older page marker', wait: late.promise }, { page: 'newer page marker' }];
  const outside = h.renderDMSession('campaign', 'gm');
  await h.flush();
  changes.campaign++;
  h.timers.get(activity.projectionTimer).fn();
  await h.flush();
  history.resolve();
  for (let n = 0; n < 20 && activity.projectionPollBusy; n++) await h.flush();
  assert.equal(activity.projectionPollBusy, false, 'the poll finished');
  assert.deepEqual(plans, [], 'both reads started');
  late.resolve();
  await outside;
  // Nothing moves now, so an idle poll redraws from the kept page: the newer one.
  await poll();
  const html = h.node('chronology').dataset.chronologyHtml;
  assert.match(html, /newer page marker/);
  assert.doesNotMatch(html, /older page marker/);
  h.pending.get(activity.attemptId).resolve({ status: 'completed' });
  await running;
});

// The read gate: while a GM response runs, each 500 ms poll asks the owner whether anything
// the page shows can have changed, and reads again only what a change reaches.
test('the GM poll reads again only what a change reaches, and nothing while idle', async () => {
  const h = harness();
  configureGM(h);
  const reads = { history: 0, projection: 0, panels: 0, checks: 0 };
  let changes = { epoch: 7, messages: 0, campaign: 0, gated: 0, held: false,
    live: { run: { active: 'a' }, activity_progress: null, context_status_hint: null, provisional: [] } };
  let failCheck = false;
  h.state.bridge.session_history_page = async () => { reads.history++; return { latest_sequence: 1, messages: [
    { sequence: 1, message_id: 'reply-1', kind: 'canonical_reference', canonical_sequence: 1,
      content: { event_type: 'talk', safe_payload: { text: 'The gate opens.' } } },
  ] }; };
  h.state.bridge.player_projection_page = async () => { reads.projection++; return []; };
  h.state.bridge.campaign_panels = async () => { reads.panels++;
    return { campaign_id: 'campaign', revision: 1 + reads.panels, surfaces: [] }; };
  h.state.bridge.display_changes = async () => {
    reads.checks++;
    if (failCheck) throw new Error('unknown command');
    return structuredClone(changes);
  };
  await h.openCampaign('campaign', 'gm');
  const running = h.submitInput('Open the gate.');
  await h.flush();
  const activity = h.state.sessionActivities.get('gm');
  const poll = async () => {
    h.timers.get(activity.projectionTimer).fn();
    for (let n = 0; n < 20 && (n === 0 || activity.projectionPollBusy); n++) await h.flush();
    assert.equal(activity.projectionPollBusy, false, 'the poll finished');
  };
  const count = async (change) => {
    change();
    const before = { ...reads };
    await poll();
    return [reads.history - before.history, reads.projection - before.projection, reads.panels - before.panels];
  };
  await poll();
  // Idle: nothing moved, so no read at all; the live progress still shows.
  for (let i = 0; i < 5; i++) {
    assert.deepEqual(await count(() => {
      changes.live.activity_progress = { attempt_id: 'a', phase: 'working', elapsed_ms: 1000 * i, revision: 1 };
    }), [0, 0, 0]);
  }
  // A message only the history shows: the history alone.
  assert.deepEqual(await count(() => { changes.messages++; }), [1, 0, 0]);
  // A campaign change: every read, once.
  assert.deepEqual(await count(() => { changes.campaign++; }), [1, 1, 1]);
  // Mechanics behind a held point: the history alone; once nothing is held, every read.
  assert.deepEqual(await count(() => { changes.gated++; changes.held = true; }), [1, 0, 0]);
  assert.deepEqual(await count(() => { changes.gated++; changes.held = false; }), [1, 1, 1]);
  // N visible changes, N reads.
  for (let i = 0; i < 3; i++) assert.deepEqual(await count(() => { changes.campaign++; }), [1, 1, 1]);
  // The run ending is read again even with no saved change.
  assert.deepEqual(await count(() => { changes.live.run = 'idle'; }), [1, 0, 0]);
  // Another owner (a restart) starts its counters again: everything is read.
  assert.deepEqual(await count(() => { changes = { ...changes, epoch: 8, campaign: 0 }; }), [1, 1, 1]);
  // An owner without the check, or a failed check, reads everything every time.
  failCheck = true;
  assert.deepEqual(await count(() => {}), [1, 1, 1]);
  assert.deepEqual(await count(() => {}), [1, 1, 1]);
  h.pending.get(activity.attemptId).resolve({ status: 'completed' });
  await running;
});

test('refreshing the current GM after a map action keeps the visible replies across a page boundary', async () => {
  const h = harness();
  configureGM(h);
  const message = sequence => ({ sequence, message_id: 'm' + sequence, kind: 'canonical_reference',
    canonical_sequence: sequence, content: { event_type: 'talk', safe_payload: { text: 'Reply ' + sequence } } });
  let latest = 2;
  const reads = [];
  h.state.bridge.session_history_page = async (id, before) => {
    reads.push([id, before ?? null]);
    return { latest_sequence: latest, next_before_sequence: latest > 2 ? latest - 1 : null,
      messages: [message(latest - 1), message(latest)] };
  };
  h.state.bridge.player_projection_page = async () => [];
  await h.openCampaign('campaign', 'gm');
  const story = h.node('chronology');
  assert.match(story.dataset.chronologyHtml, /Reply 1/);
  latest = 3;
  await h.openCampaign('campaign', 'gm');
  assert.match(story.dataset.chronologyHtml, /Reply 1[\s\S]*Reply 2[\s\S]*Reply 3/);
  assert.doesNotMatch(story.dataset.chronologyHtml, /Load older messages/);
  assert.deepEqual(reads, [['gm', null], ['gm', null]]);
});

test('live GM history reads a short tail, fills large gaps and restores full pages on close', async () => {
  const h = harness();
  configureGM(h);
  let latest = 60;
  const reads = [];
  const changes = { epoch: 1, messages: 0, campaign: 1, gated: 0, held: false, live: { run: { active: 'one' } } };
  h.state.bridge.display_changes = async () => structuredClone(changes);
  h.state.bridge.session_history_page = async (_id, before, limit = 50) => {
    reads.push([before ?? null, limit]);
    const last = before == null ? latest : before - 1;
    const first = Math.max(1, last - limit + 1);
    const messages = Array.from({ length: last - first + 1 }, (_, i) => ({
      sequence: first + i, message_id: 'm' + (first + i), kind: 'talk', content: { text: 'Line ' + (first + i) },
    }));
    return { latest_sequence: latest, messages, next_before_sequence: first > 1 ? first : null };
  };
  h.state.bridge.player_projection_page = async () => [];
  h.state.bridge.campaign_panels = async () => ({ campaign_id: 'campaign', revision: 1, surfaces: [] });
  await h.openCampaign('campaign', 'gm');
  const running = h.submitInput('Open the gate.');
  await h.flush();
  const activity = h.state.sessionActivities.get('gm');
  const poll = async () => {
    changes.messages++;
    reads.length = 0;
    h.timers.get(activity.projectionTimer).fn();
    for (let n = 0; n < 20 && (!n || activity.projectionPollBusy); n++) await h.flush();
    assert.equal(activity.projectionPollBusy, false);
  };
  await poll();
  changes.epoch++;
  await poll();
  assert.deepEqual(reads, [[null, 50]]);
  latest = 62;
  await poll();
  assert.deepEqual(reads, [[null, 12]]);
  latest = 128;
  await poll();
  assert.deepEqual(reads, [[null, 12], [117, 50], [67, 50]]);
  const saved = Array.from(h.state.displayHistory.context.messages, m => m.sequence);
  assert.deepEqual(saved, Array.from({ length: 118 }, (_, i) => i + 11));
  assert.equal(h.state.displayHistory.cursor, 11);
  changes.live.run = 'idle';
  await poll();
  assert.deepEqual(reads, [[null, 50]]);
  h.pending.get(activity.attemptId).resolve({ status: 'completed' });
  await running;
});

// The GM activity time is the time since the player sent the turn: a stale snapshot, or a read
// that is still under way, never holds it back.
test('the GM activity time keeps up with the clock while reads lag', async () => {
  const h = harness();
  configureGM(h);
  await h.openCampaign('campaign', 'gm');
  const running = h.submitInput('Rest for an hour.');
  await h.flush();
  const activity = h.state.sessionActivities.get('gm');
  const shown = () => h.node('chronology').dataset.chronologyHtml.match(/data-activity-time[^>]*>([^<]*)</)?.[1];
  // Sent 148 s ago; the owner's last snapshot says 5 s.
  activity.startedAt = Date.now() - 148_000;
  h.state.bridge.session_context = async () => ({ messages: [], activity_progress: {
    attempt_id: activity.attemptId, phase: 'compacting', elapsed_ms: 5000, quiet_ms: 0, revision: 3 } });
  await h.renderDMSession('campaign', 'gm');
  assert.equal(shown(), '2m 28s');
  assert.match(h.node('chronology').dataset.chronologyHtml, new RegExp(`data-activity-started="${activity.startedAt}"`));
  // A read still under way: the poll is skipped, and the clock moves on anyway.
  activity.projectionPollBusy = true;
  const row = { textContent: '2m 28s' };
  const chronology = h.node('chronology');
  const querySelector = chronology.querySelector;
  activity.startedAt -= 81_000;
  chronology.querySelector = (selector) =>
    selector === `[data-activity-started="${activity.startedAt}"]` ? row : null;
  h.timers.get(activity.projectionTimer).fn();
  chronology.querySelector = querySelector;
  assert.equal(row.textContent, '3m 49s');
  activity.projectionPollBusy = false;
  // A snapshot ahead of the local clock (a restored page) is shown as it is.
  activity.startedAt = Date.now() - 1000;
  h.state.bridge.session_context = async () => ({ messages: [], activity_progress: {
    attempt_id: activity.attemptId, phase: 'provider', elapsed_ms: 65_000, quiet_ms: 0, revision: 4 } });
  await h.renderDMSession('campaign', 'gm');
  assert.equal(shown(), '1m 05s');
  h.pending.get(activity.attemptId).resolve({ status: 'completed' });
  await running;
});

// At the close of a GM turn the owner gives the session its references to what it
// presents (the closing narration and the result cards) before it moves the presentation point
// that lets the panels change. Polled at every step, the page never shows the fight map without
// the narration that introduces it, nor takes the map away before the card that ends the fight:
// the story leads, the panels follow.
test('the close of a GM turn shows its story no later than its panels change', async () => {
  const h = harness();
  configureGM(h);
  const changes = { epoch: 7, messages: 0, campaign: 0, gated: 0, held: false,
    live: { run: { active: 'a' }, activity_progress: null, context_status_hint: null, provisional: [] } };
  // What the owner holds: the story's references, then the moved point (the panels' map).
  let referenced = false;
  let presented = false;
  // Then the fight's end: its card's reference, then the moved point (the panels lose the map).
  let endReferenced = false;
  let ended = false;
  const narration = 'Steel rings as the wolves close in.';
  const card = (/** @type {string} */ title) => ({ status: 'committed',
    result: { status: 'committed', result_card: { version: 1, title, summary: [], details: [], actions: [] } } });
  h.state.bridge.session_history_page = async () => ({
    latest_sequence: endReferenced ? 3 : referenced ? 2 : 1,
    messages: [
      { sequence: 1, message_id: 'user-1', kind: 'user', content: { text: 'We attack them.' } },
      ...(referenced ? [{ sequence: 2, message_id: 'reply-1', kind: 'canonical_reference',
        canonical_sequence: 1, content: { event_type: 'talk', safe_payload: { text: narration } } }] : []),
      ...(endReferenced ? [{ sequence: 3, message_id: 'end-card', kind: 'canonical_reference',
        canonical_sequence: 2, content: { event_type: 'tool_result', safe_payload: card('Combat Ended') } }] : []),
    ],
  });
  // The player's projection holds back what the point has not reached yet, as the owner's does.
  h.state.bridge.player_projection_page = async () =>
    ended ? [{ kind: 'tool_card', sequence: 2, safe_payload: card('Combat Ended') }] : [];
  h.state.bridge.campaign_panels = async () => ended
    ? { campaign_id: 'campaign', revision: 3, surfaces: [] }
    : presented
      ? { campaign_id: 'campaign', revision: 2, surfaces: [{ id: 'fight-map', kind: 'map', title: 'Fight', actions: [] }] }
      : { campaign_id: 'campaign', revision: 1, surfaces: [] };
  h.state.bridge.display_changes = async () => structuredClone(changes);
  await h.openCampaign('campaign', 'gm');
  const running = h.submitInput('We attack them.');
  await h.flush();
  const activity = h.state.sessionActivities.get('gm');
  const shown = () => ({
    map: Boolean(h.state.panelProjection?.surfaces?.some((surface) => surface.id === 'fight-map')),
    narration: String(h.node('chronology').dataset.chronologyHtml || '').includes(narration),
    ended: String(h.node('chronology').dataset.chronologyHtml || '').includes('Combat Ended'),
  });
  // Each poll, and after it the map is never on the page without the narration, and never gone
  // once shown until the card that ends the fight is.
  let mapShown = false;
  const poll = async () => {
    h.timers.get(activity.projectionTimer).fn();
    for (let n = 0; n < 20 && (n === 0 || activity.projectionPollBusy); n++) await h.flush();
    assert.equal(activity.projectionPollBusy, false, 'the poll finished');
    const now = shown();
    assert.ok(!now.map || now.narration, 'the map shows before the narration that introduces it');
    assert.ok(now.map || !mapShown || now.ended, 'the map leaves before the card that ends the fight');
    mapShown ||= now.map;
    return { map: now.map, narration: now.narration, ended: now.ended };
  };
  assert.deepEqual(await poll(), { map: false, narration: false, ended: false });
  // The fight starts behind the held presentation point: only the history is read again.
  changes.gated++;
  changes.held = true;
  assert.deepEqual(await poll(), { map: false, narration: false, ended: false });
  // The close: first the session's references, then the moved point.
  referenced = true;
  changes.messages++;
  assert.deepEqual(await poll(), { map: false, narration: true, ended: false });
  presented = true;
  changes.gated++;
  changes.held = false;
  assert.deepEqual(await poll(), { map: true, narration: true, ended: false });
  // The fight ends behind a held point, then the close of that turn: the card's reference first.
  changes.gated++;
  changes.held = true;
  assert.deepEqual(await poll(), { map: true, narration: true, ended: false });
  endReferenced = true;
  changes.messages++;
  assert.deepEqual(await poll(), { map: true, narration: true, ended: true });
  ended = true;
  changes.gated++;
  changes.held = false;
  assert.deepEqual(await poll(), { map: false, narration: true, ended: true });
  h.pending.get(activity.attemptId).resolve({ status: 'completed' });
  await running;
});

// A poll that reads both the story and the panels reads the panels first and draws them after the
// story: when the owner presents between the two reads, the story is the newer one, so the map
// still never shows without the narration that introduces it.
test('a presentation between the reads of one poll never puts the panels ahead of the story', async () => {
  const h = harness();
  configureGM(h);
  const changes = { epoch: 7, messages: 0, campaign: 0, gated: 0, held: false,
    live: { run: { active: 'a' }, activity_progress: null, context_status_hint: null, provisional: [] } };
  let presented = false;
  // When set, the owner presents (references, then the moved point) just after the poll's next read.
  let presentAfterNextRead = false;
  const narration = 'Steel rings as the wolves close in.';
  /** @template T @param {T} value @returns {T} */
  const answered = (value) => {
    if (presentAfterNextRead) {
      presentAfterNextRead = false;
      presented = true;
      changes.messages++;
      changes.gated++;
    }
    return value;
  };
  h.state.bridge.session_history_page = async () => answered({
    latest_sequence: presented ? 2 : 1,
    messages: [
      { sequence: 1, message_id: 'user-1', kind: 'user', content: { text: 'We attack them.' } },
      ...(presented ? [{ sequence: 2, message_id: 'reply-1', kind: 'canonical_reference',
        canonical_sequence: 1, content: { event_type: 'talk', safe_payload: { text: narration } } }] : []),
    ],
  });
  h.state.bridge.player_projection_page = async () => answered([]);
  h.state.bridge.campaign_panels = async () => answered(presented
    ? { campaign_id: 'campaign', revision: 2, surfaces: [{ id: 'fight-map', kind: 'map', title: 'Fight', actions: [] }] }
    : { campaign_id: 'campaign', revision: 1, surfaces: [] });
  h.state.bridge.display_changes = async () => structuredClone(changes);
  await h.openCampaign('campaign', 'gm');
  const running = h.submitInput('We attack them.');
  await h.flush();
  const activity = h.state.sessionActivities.get('gm');
  const poll = async () => {
    h.timers.get(activity.projectionTimer).fn();
    for (let n = 0; n < 20 && (n === 0 || activity.projectionPollBusy); n++) await h.flush();
    assert.equal(activity.projectionPollBusy, false, 'the poll finished');
    const now = {
      map: Boolean(h.state.panelProjection?.surfaces?.some((surface) => surface.id === 'fight-map')),
      narration: String(h.node('chronology').dataset.chronologyHtml || '').includes(narration),
    };
    assert.ok(!now.map || now.narration, 'the map shows before the narration that introduces it');
    return now;
  };
  assert.deepEqual(await poll(), { map: false, narration: false });
  // Another campaign change sends the next poll to both reads, and the owner presents between them.
  changes.campaign++;
  presentAfterNextRead = true;
  const caught = await poll();
  assert.equal(presentAfterNextRead, false, 'the owner presented during the poll');
  assert.equal(caught.map, false, 'the panels were read before the presentation');
  // The next poll draws the moved panels.
  assert.deepEqual(await poll(), { map: true, narration: true });
  h.pending.get(activity.attemptId).resolve({ status: 'completed' });
  await running;
});

// In a long session the page keeps the projection it has read and asks the owner only for
// what follows it. The kept cards' buttons are checked again with every read, so a button never
// shows what the campaign does not allow now. When the owner says the kept page is stale (a speaker's
// label or the Ruleset lock changed), the page reads its whole window again.
test('the GM poll reads only the projection after the kept page and keeps its card buttons current', async () => {
  const h = harness();
  configureGM(h);
  const changes = { epoch: 7, messages: 0, campaign: 0, gated: 0, held: false,
    live: { run: { active: 'a' }, activity_progress: null, context_status_hint: null, provisional: [] } };
  const card = (/** @type {boolean} */ available, /** @type {string | null} */ reason) => ({
    tool_name: 'attack', action_id: 'strike',
    result: { status: 'committed', result_card: { version: 1, title: 'Strike', summary: [], details: [],
      actions: [{ label: 'Strike again', tool: 'attack', parameters: {} }] } },
    result_card_action_availability: [available], result_card_action_reasons: [reason],
  });
  // The owner's campaign: the card (event 1), then a TALK line per later event.
  let lines = 0;
  let button = /** @type {[boolean, string | null]} */ ([true, null]);
  let key = 'key-1';
  const line = (/** @type {number} */ index) => `Line ${index} of the fight.`;
  h.state.bridge.session_history_page = async () => ({ latest_sequence: 2 + lines, messages: [
    { sequence: 1, message_id: 'user-1', kind: 'user', content: { text: 'We attack.' } },
    { sequence: 2, message_id: 'card-1', kind: 'canonical_reference', canonical_sequence: 1,
      content: { event_type: 'tool_result', safe_payload: card(true, null) } },
    ...Array.from({ length: lines }, (_, index) => ({ sequence: 3 + index, message_id: `line-${index}`,
      kind: 'canonical_reference', canonical_sequence: 2 + index,
      content: { event_type: 'talk', safe_payload: { text: line(index) } } })),
  ] });
  const item = (/** @type {number} */ sequence) => sequence === 1
    ? { kind: 'tool_card', sequence: 1, action_id: 'strike', safe_payload: card(...button) }
    : { kind: 'talk', sequence, text: line(sequence - 2), safe_payload: { text: line(sequence - 2) } };
  const calls = [];
  h.state.bridge.player_projection_page = async () => { throw new Error('the page reads through the update'); };
  h.state.bridge.player_projection_update = async (campaignId, after, given, kept) => {
    calls.push({ after, key: given, kept });
    if (given !== null && given !== key) return { stale: true };
    const newest = 1 + lines;
    const items = [];
    for (let sequence = (after ?? 0) + 1; sequence <= newest; sequence++) items.push(item(sequence));
    const cards = (given === null ? [] : kept).map((/** @type {string} */ id) => ({ action_id: id,
      result_card_action_availability: [button[0]], result_card_action_reasons: [button[1]] }));
    return { items, through: newest, key, cards };
  };
  h.state.bridge.campaign_panels = async () => ({ campaign_id: 'campaign', revision: 1, surfaces: [] });
  h.state.bridge.display_changes = async () => structuredClone(changes);
  await h.openCampaign('campaign', 'gm');
  // Opening the chat reads the whole window (after the history's first event).
  assert.deepEqual(structuredClone(calls), [{ after: 0, key: null, kept: [] }]);
  const running = h.submitInput('Strike the wolf.');
  await h.flush();
  const activity = h.state.sessionActivities.get('gm');
  const poll = async (/** @type {() => void} */ change) => {
    change();
    changes.campaign++;
    calls.length = 0;
    h.timers.get(activity.projectionTimer).fn();
    for (let n = 0; n < 20 && (n === 0 || activity.projectionPollBusy); n++) await h.flush();
    assert.equal(activity.projectionPollBusy, false, 'the poll finished');
    return { calls: structuredClone(calls), html: h.node('chronology').dataset.chronologyHtml };
  };
  const disabled = /disabled title="The wolf is down"/;
  let read = await poll(() => {});
  assert.ok(read.calls.every((call) => call.key === 'key-1'), 'every read after the first follows the kept page');
  // A new line and a button that changed under the page: only the line is read, and the kept
  // card's button is checked again.
  read = await poll(() => { lines++; button = [false, 'The wolf is down']; });
  assert.deepEqual(read.calls, [{ after: 1, key: 'key-1', kept: ['strike'] }]);
  assert.match(read.html, /Line 0 of the fight\./);
  read = await poll(() => { lines++; button = [true, null]; });
  assert.deepEqual(read.calls, [{ after: 2, key: 'key-1', kept: ['strike'] }]);
  assert.match(read.html, /Line 1 of the fight\./);
  // The owner finds the kept page stale: the page reads its whole window again, then carries on.
  read = await poll(() => { lines++; key = 'key-2'; });
  assert.deepEqual(read.calls, [{ after: 3, key: 'key-1', kept: ['strike'] }, { after: 0, key: null, kept: [] }]);
  assert.match(read.html, /Line 2 of the fight\./);
  read = await poll(() => { lines++; button = [false, 'The wolf is down']; });
  assert.deepEqual(read.calls, [{ after: 4, key: 'key-2', kept: ['strike'] }]);
  h.pending.get(activity.attemptId).resolve({ status: 'completed' });
  await running;
  // Once the response ends, the kept page is drawn again without a read: every line, and the card's
  // button as the last update left it, not as the page first read it.
  calls.length = 0;
  await h.renderDMSession('campaign', 'gm', { reuseProjection: true });
  const html = h.node('chronology').dataset.chronologyHtml;
  assert.deepEqual(structuredClone(calls), [], 'the kept page is drawn again without a read');
  for (let index = 0; index < 4; index++) assert.match(html, new RegExp(line(index).replace('.', '\\.')));
  assert.match(html, disabled, 'the kept button follows the campaign');
});

test('on a GM-controlled creature’s turn the failed-turn choices say that leaving it ends that creature’s turn', async () => {
  const h = harness();
  configureGM(h);
  const projection = {
    campaign_id: 'campaign',
    revision: 3,
    player_control: { available: true, actors: [{ id: 'neri' }] },
    surfaces: [
      {
        id: 'encounter',
        renderer: 'encounter',
        actions: [],
        data: {
          combat: { encounter_active: true, turn_active: true, current_actor: 'grey-wolf', active_actor: 'grey-wolf', round: 1 },
          participants: [{ id: 'grey-wolf', data: { name: 'Grey Wolf' } }],
        },
      },
    ],
  };
  h.state.bridge.campaign_panels = async () => projection;
  h.state.bridge.player_projection = async () => [{ kind: 'retry', safe_payload: {
    failed_attempt_id: 'failed', interruption_id: 'wolf-turn', saved_changes: true, can_redirect: false,
    failure_category: 'provider_turn_needs_player', mistake: 'ruleset_failure',
  } }];
  await h.openCampaign('campaign', 'gm');
  h.state.panelProjection = projection;
  await h.openCampaign('campaign', 'gm');
  h.state.panelProjection = projection;
  const gate = () => h.window.SylviaGamePanels.panelGateReason();
  let html = h.node('chronology').dataset.chronologyHtml;
  assert.match(html, /struggling with Grey Wolf’s turn/);
  assert.match(html, /If you stop, Grey Wolf takes no new action and its turn ends when you send your next message\./);
  assert.match(html, /data-action="leave-interrupted-turn"[^>]*>Stop here/);
  assert.equal(gate(), 'The GM didn’t finish Grey Wolf’s turn. Use Keep trying or Stop here in the Story.');
  // A Stop here chosen on an earlier interruption does not speak for this one.
  h.state.sessionActivities.get('gm').interruptChoice = { kind: 'left', interruptionId: 'earlier-wolf-turn' };
  assert.equal(gate(), 'The GM didn’t finish Grey Wolf’s turn. Use Keep trying or Stop here in the Story.');
  // Stop here: the card and the controls say the next message ends the wolf's turn.
  h.state.sessionActivities.get('gm').interruptChoice = { kind: 'left', interruptionId: 'wolf-turn' };
  await h.openCampaign('campaign', 'gm');
  h.state.panelProjection = projection;
  html = h.node('chronology').dataset.chronologyHtml;
  assert.match(html, /Stopped here\. When you send your next message, Grey Wolf takes no new action, its turn ends and the game goes on\./);
  assert.equal(gate(), 'The GM didn’t finish Grey Wolf’s turn. It ends when you send your next message.');
  // A held message: Retry, or end the wolf's turn and send.
  h.state.sessionActivities.get('gm').interruptChoice = { kind: 'held', text: 'I wait' };
  await h.openCampaign('campaign', 'gm');
  h.state.panelProjection = projection;
  html = h.node('chronology').dataset.chronologyHtml;
  assert.match(html, /Sylvia couldn&#39;t finish Grey Wolf’s turn\. Your message is waiting: retry the turn, or end Grey Wolf’s turn here and send your message\./);
  assert.match(html, /data-action="discard-and-send"[^>]*>End its turn and send/);
  assert.equal(gate(), 'The GM didn’t finish Grey Wolf’s turn. Use Retry or End its turn and send in the Story.');
  // On the player's own turn the words stay as they were.
  projection.surfaces[0].data.combat.current_actor = 'neri';
  projection.surfaces[0].data.combat.active_actor = 'neri';
  await h.openCampaign('campaign', 'gm');
  h.state.panelProjection = projection;
  html = h.node('chronology').dataset.chronologyHtml;
  assert.match(html, /data-action="discard-and-send"[^>]*>Discard and send/);
  assert.notEqual(gate().startsWith('The GM didn’t finish'), true);
});

// Every button that saves an action, after every way a turn is left open: the Game Master is asked
// for the action's response, and so plays the turn that follows.
const openTurns = {
  'the player pressed Stop': [{ can_redirect: true, failure_category: 'user_cancelled' }, null],
  'the player chose Stop here': [
    { can_redirect: false, failure_category: 'provider_turn_needs_player', mistake: 'rejected_call' },
    { kind: 'left', interruptionId: 'open-turn' },
  ],
  'the reply failed': [{ can_redirect: false, failure_category: 'provider_unavailable' }, null],
};
const pressedButtons = {
  'an action answered without asking': async (h) => {
    h.state.bridge.campaign_panels = async () => ({ campaign_id: 'campaign', surfaces: [],
      response_action: { action_id: 'saved-attack', session_id: 'gm', automatic: true, available: true } });
    await h.respondToPlayerAction('campaign', 'gm', 'saved-attack');
  },
  'an action the player asks about': (h) => h.submitInput('', { playerAction: {
    campaignId: 'campaign', sessionId: 'gm', actionId: 'saved-attack', automatic: false } }),
  'queued actions': (h) => runQueue(h, ['attack', 'move']),
  'End turn': (h) => runQueue(h, ['pass']),
};

/** Queue `ids` and execute them with a stand-in owner that commits every step. */
async function runQueue(h, ids) {
  let saved = null;
  Object.assign(h.state.bridge, {
    snapshot: async () => ({ revision: 3 }),
    action_sequence: async () => saved && structuredClone(saved),
    compose_action_sequence: async (command) => {
      saved = { ...structuredClone(command), version: command.expected_version + 1, status: 'ready',
        confirmation: 'consent', committed_action_ids: [],
        steps: command.steps.map((step) => ({ ...structuredClone(step), label: step.source.action_id, status: 'pending',
          response_policy: step.source.action_id === 'pass' ? 'automatic' : 'on_request' })) };
      return structuredClone(saved);
    },
    execute_action_sequence: async () => {
      saved = { ...saved, version: saved.version + 1, status: 'completed',
        steps: saved.steps.map((step) => ({ ...step, status: 'committed',
          receipt: { action_id: `saved-${step.source.action_id}`, status: 'committed' } })) };
      saved.committed_action_ids = saved.steps.map((step) => step.receipt.action_id);
      return structuredClone(saved);
    },
  });
  const queue = h.window.SylviaActionQueue;
  for (const [index, id] of ids.entries()) {
    const source = { kind: 'panel', surface_id: 'buttons', action_id: id };
    await queue.appendQueuedAction({ source, selection: null, operation_id: id }, { flush: index === ids.length - 1 });
  }
}

for (const [left, [retry, choice]] of Object.entries(openTurns))
  for (const [button, press] of Object.entries(pressedButtons))
    test(`the Game Master answers ${button} after ${left}`, async () => {
      const h = harness();
      configureGM(h);
      h.state.bridge.player_projection = async () => [{ kind: 'retry', safe_payload: {
        failed_attempt_id: 'failed', interruption_id: 'open-turn', saved_changes: true, ...retry } }];
      await h.openCampaign('campaign', 'gm');
      const activity = h.state.sessionActivities.get('gm');
      activity.interruptChoice = choice;
      assert.equal(activity.retryBasis?.interruption_id, 'open-turn');
      const pressed = press(h);
      await Promise.race([pressed, new Promise((resolve) => setTimeout(resolve, 200))]);
      assert.equal(h.calls.submissions.length, 1, h.node('status-text').textContent);
      const [command] = h.calls.submissions;
      assert.match(command.player_action_id, /^saved-/);
      assert.equal(command.user_text, '');
      h.pending.get(command.attempt_id).resolve({ status: 'completed' });
      await pressed;
    });

test('what a finished reply left unsaved is a note under the story, with play open, until it is saved', async () => {
  const h = harness();
  configureGM(h);
  const note = "This reply is finished, but the game couldn't save all of it.";
  let projections = [{ kind: 'unsaved_records', text: note, safe_payload: {} }];
  h.state.bridge.player_projection = async () => projections;
  h.state.bridge.session_history_page = async () => ({ latest_sequence: 2, messages: [
    { sequence: 1, message_id: 'left', kind: 'evidence', content: { kind: 'reply_records_unsaved', unsaved: ['facts'] } },
    { sequence: 2, message_id: 'saved', kind: 'evidence', content: { kind: 'reply_records_saved' } }] });
  await h.openCampaign('campaign', 'gm');
  const story = () => h.node('chronology').dataset.chronologyHtml;
  assert.equal(story().split('This reply is finished').length, 2);
  assert.doesNotMatch(story(), /reply_records|Manual Retry/);
  assert.equal(h.state.sessionActivities.get('gm').retryBasis ?? null, null);
  assert.equal(h.node('player-input').disabled, false);
  projections = [];
  await h.openCampaign('campaign', 'gm');
  assert.doesNotMatch(story(), /This reply is finished/);
});
