// #619: saved models with no default still start a new chat, and a step that needs the chat's
// model says how to choose one.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const vm = require('node:vm');
const { webcrypto } = require('node:crypto');
const { section } = require('./frontend_sources.cjs');

const sol = { provider_id: 'chatgpt_subscription', model_id: 'chatgpt-subscription/gpt-6.2-sol' };
const opus = { provider_id: 'claude_code', model_id: 'claude-code/opus' };
const plain = (value) => JSON.parse(JSON.stringify(value));

// The model helpers of settings-models.js, run against the given models and saved default.
function modelHelpers(models, savedDefault, nodes = {}) {
  const status = [];
  const context = {
    state: { modelChoices: models, providerSettings: savedDefault ? { default_model: savedDefault } : {} },
    $: (id) => nodes[id],
    setInlineStatus: (text, target) => status.push([text, target]),
    status,
  };
  vm.runInNewContext(section('  function defaultModelChoice() {',
    '  // Refresh chat controls without overriding the Ruleset'), context);
  return context;
}

test('a new chat starts with the default model, else the first configured one', () => {
  assert.deepEqual(plain(modelHelpers([sol, opus], opus).newChatModelChoice()), opus);
  assert.deepEqual(plain(modelHelpers([sol, opus], null).newChatModelChoice()), sol);
  // A saved default that is no longer configured falls back too.
  assert.deepEqual(plain(modelHelpers([sol, opus], { provider_id: 'gone', model_id: 'gone/model' })
    .newChatModelChoice()), sol);
  assert.equal(modelHelpers([], null).newChatModelChoice(), null);
});

test('a step without a chat model says how to choose one and focuses the model button', () => {
  const picker = { disabled: false, focused: 0, focus() { this.focused += 1; } };
  const withModels = modelHelpers([sol, opus], null, { 'chat-model-picker-btn': picker });
  withModels.refuseWithoutModel('construction');
  assert.equal(withModels.status.length, 1);
  const [text, target] = withModels.status[0];
  assert.equal(target, 'construction');
  assert.match(text, /model button beside Send/);
  assert.match(text, /Settings › Models/);
  assert.doesNotMatch(text, /No configured models/);
  assert.equal(picker.focused, 1);

  const disabledPicker = { disabled: true, focused: 0, focus() { this.focused += 1; } };
  const none = modelHelpers([], null, { 'chat-model-picker-btn': disabledPicker });
  none.refuseWithoutModel('construction');
  assert.match(none.status[0][0], /No models are set up yet\. Add one in Settings › Models/);
  assert.equal(disabledPicker.focused, 0, 'nothing to choose: focus stays put');
});

for (const [label, savedDefault, expected] of [
  ['the default model', opus, opus],
  ['the first configured model when there is no default', null, sol],
]) {
  test(`New Campaign creates its interview with ${label}`, async () => {
    const helpers = modelHelpers([sol, opus], savedDefault);
    const drafts = [];
    const context = {
      crypto: webcrypto,
      state: { view: 'home', bridge: { create_guided_campaign_draft: async (command) => {
        drafts.push(command);
        return { campaign_id: 'draft', builder_session_id: 'interview', construction_revision: 0 };
      } } },
      $: () => ({}),
      hideConstructionPanel() {}, setInlineStatus() {}, refreshCampaignIndex: async () => {},
      openCampaign: async () => {}, friendlyCommandError: (label, error) => `${label}: ${error.message}`,
      newChatModelChoice: helpers.newChatModelChoice,
    };
    vm.runInNewContext(section('  async function startCampaignBuilder(', '  async function beginConstruction()'), context);
    await context.startCampaignBuilder();
    assert.equal(drafts.length, 1);
    assert.equal(drafts[0].provider_id, expected.provider_id);
    assert.equal(drafts[0].model_id, expected.model_id);
    assert.notEqual(drafts[0].provider_id, 'unconfigured.local');
  });
}

for (const [label, models, savedDefault, expected] of [
  ['leaves the model to the owner when a default is saved', [sol, opus], opus, { provider_id: null, model_id: null }],
  ['names the first configured model when there is no default', [sol, opus], null,
    { provider_id: sol.provider_id, model_id: sol.model_id }],
  ['sends Settings to Models when nothing is configured', [], null, null],
]) {
  test(`Build Something ${label}`, async () => {
    const helpers = modelHelpers(models, savedDefault);
    const created = [], opened = [];
    const nodes = { 'models-action-status': { textContent: '' }, 'player-input': { value: '', focus() {} } };
    const context = {
      state: { bridge: { create_builder_chat: async (command) => {
        created.push(command);
        return { session: { session_id: 'builder-chat' } };
      } } },
      $: (id) => nodes[id],
      setInlineStatus() {}, openSettings: (tab) => opened.push(tab),
      refreshBuilderChats: async () => {}, openBuilderChat: async () => {}, saveSelectedSessionDraft() {},
      defaultModelChoice: helpers.defaultModelChoice, newChatModelChoice: helpers.newChatModelChoice,
    };
    vm.runInNewContext(section('  async function startBuilderChat(', '  async function openReadyCampaign('), context);
    await context.startBuilderChat();
    if (!expected) {
      assert.deepEqual(created, []);
      assert.deepEqual(opened, ['models']);
      return;
    }
    assert.equal(created.length, 1);
    assert.equal(created[0].provider_id, expected.provider_id);
    assert.equal(created[0].model_id, expected.model_id);
  });
}

// #262: a chat whose saved model isn't configured here shows no internal provider or model ID.
function renderPicker(models, saved) {
  const nodes = {};
  const node = (id) => (nodes[id] ||= { id, value: '', textContent: '', innerHTML: '', attributes: {},
    setAttribute(name, value) { this.attributes[name] = value; } });
  node('chat-model-choice').value = '';
  const context = {
    state: { modelChoices: models, activeSessionId: 'chat', chatModelMode: 'current',
      sessionReasoning: { sessionId: 'chat', modelState: { current: saved } } },
    $: node, escapeHtml: (text) => String(text), chatModelModeLabel: () => 'Switch this chat.',
    document: { querySelectorAll: () => [] },
  };
  vm.runInNewContext(section('  function renderChatModelPicker() {', '  function selectedModelChoice('), context);
  context.renderChatModelPicker();
  const button = nodes['chat-model-picker-btn'];
  return { text: button.textContent, label: button.attributes['aria-label'], title: button.title,
    hint: nodes['chat-model-hint'].textContent };
}

test('the model button names a missing saved model without its internal IDs', () => {
  const missing = renderPicker([sol], { provider_id: 'custom-00a6f1c2', model_id: 'custom-00a6f1c2/llama' });
  assert.equal(missing.text, 'Model not set up here');
  for (const shown of [missing.text, missing.label, missing.title]) {
    assert.doesNotMatch(shown, /custom-00a6|unconfigured/);
  }
  assert.match(missing.label, /not set up on this computer\. Choose a configured model\./);
  assert.match(missing.hint, /Choose a configured model/);

  const named = renderPicker([sol], { provider_id: 'custom-00a6f1c2', model_id: 'custom-00a6f1c2/llama',
    model_name: 'Llama 3' });
  assert.equal(named.text, 'Unavailable: Llama 3');
  assert.doesNotMatch(named.label, /custom-00a6/);

  const configured = renderPicker([{ ...sol, provider_name: 'ChatGPT', model_name: 'GPT-6.2-Sol' }], sol);
  assert.equal(configured.text, 'GPT-6.2-Sol');
  assert.equal(configured.label, 'Model: ChatGPT · GPT-6.2-Sol · this chat');
});
