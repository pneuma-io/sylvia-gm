// Failed creation must report its error on the surface where it was requested.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const vm = require('node:vm');
const { webcrypto } = require('node:crypto');
const { pageDom, section } = require('./frontend_sources.cjs');

for (const homeVisible of [true, false]) {
  test(`Campaign creation failure is visible with Home ${homeVisible ? 'open' : 'closed'}`, async () => {
    const builder = section('  async function startCampaignBuilder(', '  async function beginConstruction()');
    const nodes = {
      'home-view': { hidden: !homeVisible },
      'session-status-text': { textContent: '', insertAdjacentHTML() {} },
      'home-action-status': { textContent: '', hidden: true, insertAdjacentHTML() {} },
    };
    const notices = [];
    const context = {
      crypto: webcrypto,
      state: { view: homeVisible ? 'home' : 'session', bridge: { create_guided_campaign_draft: async () => {
        throw new Error('Saved campaign could not be verified');
      } } },
      hideConstructionPanel() {},
      newChatModelChoice: () => ({ provider_id: 'provider', model_id: 'model' }),
      ...pageDom(),
      $: (id) => nodes[id],
      window: { alert: (message) => notices.push(message) },
    };
    vm.runInNewContext(section('  function setInlineStatus(', '  function selectedStatus(') + builder, context);
    await context.startCampaignBuilder();
    const feedback = nodes[homeVisible ? 'home-action-status' : 'session-status-text'];
    assert.match(feedback.textContent, /Saved campaign could not be verified/);
    assert.equal(feedback.hidden, false);
    assert.deepEqual(notices, []);
  });
}
// Component regression; native QA separately exercises the production bridge.
// With no lorebook to offer, the Start is what it was; with one offered, leaving it unticked is sent too.
for (const [configured, lorebooks] of [[true, null], [true, []], [false, null]]) {
  test(`Ready to Begin honours selected chat model without global default: ${configured}, lorebooks ${JSON.stringify(lorebooks)}`, async () => {
    const nodes={};
    for(const id of ['construction-name','construction-package','construction-boundaries','construction-preferences','construction-premise','construction-setting','rift-archetype','construction-template']) nodes[id]={value:''};
    nodes['construction-name'].value='Selected model QA'; nodes['construction-package'].value='sylvia.srd-lite.bg3';nodes['rift-archetype'].value='tavin-bell';
    nodes['construction-no-requests']={checked:true};nodes['rift-companions']={querySelectorAll:()=>[]};
    for(const id of ['begin-construction-btn','cancel-construction-btn','discard-construction-btn','construction-next-btn','construction-back-btn']) nodes[id]={disabled:false};
    const calls=[],feedback=[];
    const context={state:{constructionAnswers:{},constructionDraftId:'draft',activeSessionId:'interview',bridge:{start_guided_campaign:async command=>{calls.push(command);return {campaign_id:'campaign',builder_session_id:'interview'};}}},
      $:id=>nodes[id],selectedModelChoice:()=>configured?{provider_id:'chatgpt_subscription',model_id:'chatgpt-subscription/gpt-6.1-sol'}:null,
      defaultModelChoice:()=>{throw new Error('No global default must be required');},setInlineStatus:(text)=>feedback.push(text),refuseWithoutModel:(target)=>feedback.push(`refused:${target}`),campaignPartySelectionProblem:()=>null,
      campaignLorebooks:()=>lorebooks,usesBundledCampaignSetup:()=>false,selectedCampaignPlan:()=>({id:'a-debt-in-iron'}),hideConstructionPanel(){},refreshCampaignIndex:async()=>{},openCampaign:async()=>{},finalizeSelectedConstruction:async()=>calls.push('finalize'),chooseChatStart:async request=>({provider_id:request.model.provider_id,model_id:request.model.model_id}),newCampaignChatStart:()=>null,friendlyCommandError:(_label,e)=>e.message,updateCampaignPartyActionAvailability(){}};
    vm.runInNewContext(section('  async function beginConstruction() {','  async function finalizeSelectedConstruction('),context);await context.beginConstruction();
    if(configured){assert.equal(calls.length,2);assert.equal(calls[0].player_character_id,'tavin-bell');assert.equal(calls[1],'finalize');assert.equal('lorebooks' in calls[0],lorebooks!==null);if(lorebooks)assert.deepEqual(calls[0].lorebooks,lorebooks);assert.ok(!feedback.includes('refused:construction'));}
    else {assert.equal(calls.length,0);assert.deepEqual(feedback,['refused:construction']);}
    assert.equal(nodes['begin-construction-btn'].disabled,false);
  });
}
