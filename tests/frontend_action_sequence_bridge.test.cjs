// The main-window transport must expose the executable queue's real Tauri adapters.
const {test}=require('node:test'),assert=require('node:assert/strict');
const { runFrontend } = require('./frontend_sources.cjs');
test('main Tauri bridge forwards inspected queue identities and exact confirmed execution',async()=>{
  const calls=[];
  const context={window:{__TAURI__:{core:{invoke:async(name,args)=>{
    calls.push({name,args});return {accepted:true};
  }}}},document:{addEventListener(){}}};
  runFrontend(context,{expose:{bridgeQA:['createHostBridge','panelWindowBridge']}});
  const bridge=context.window.bridgeQA.createHostBridge();
  assert.equal(typeof bridge.compose_action_sequence,'function');
  assert.equal(typeof bridge.execute_action_sequence,'function');
  await bridge.action_sequence({session_id:'gm',sequence_id:'queue'});
  const composition={campaign_id:'campaign',session_id:'gm',sequence_id:'queue',expected_version:0,
    expected_revision:7,steps:[{step_id:'first',source:{kind:'panel',surface_id:'map',action_id:'move'},
      selection:{actor:'hero',destination:[0,5,0],map_revision:7}}]};
  await bridge.compose_action_sequence(composition);
  const execution={campaign_id:'campaign',session_id:'gm',sequence_id:'queue',expected_version:1,
    confirmation:'exact-confirmation'};
  await bridge.execute_action_sequence(execution);
  assert.deepEqual(JSON.parse(JSON.stringify(calls)),[
    {name:'action_sequence',args:{sessionId:'gm',sequenceId:'queue'}},
    {name:'compose_action_sequence',args:{command:composition}},
    {name:'execute_action_sequence',args:{command:execution}}]);
  const child=context.window.bridgeQA.panelWindowBridge();
  assert.equal(child.compose_action_sequence,undefined,'Queue remains in its owning main window');
});

test('Builder panels never read campaign queue authority or retain an enabled queue mode',async()=>{
  const context={window:{},document:{addEventListener(){},getElementById:()=>({textContent:'',hidden:false})}};
  runFrontend(context,{inject:[['gamePanels','gamePanels=()=>({effectRevision:()=>null});'],
    ['renderRulesetPanelProjection','renderRulesetPanelProjection=()=>{};']],
  expose:{builderQueueQA:['state','renderRulesetPanels','sequenceMarkup']}});
  const api=context.window.builderQueueQA;
  let queueReads=0;
  Object.assign(api.state,{activeCampaignId:'campaign',activeSessionId:'builder',activeSessionRole:'builder',
    sequenceMode:true,view:'session',bridge:{
      campaign_panels:async()=>({campaign_id:'campaign',revision:0,surfaces:[]}),
      action_sequence:async()=>{queueReads++;return null;},compose_action_sequence:async()=>{throw Error('Cannot compose here');}
    }});
  assert.equal(api.sequenceMarkup(),'');
  await api.renderRulesetPanels('campaign',true);
  assert.equal(queueReads,0,'A campaign-bound Builder must not call the DM queue API');
  api.state.activeSessionRole='dm';
  assert.notEqual(api.sequenceMarkup(),'');
  await api.renderRulesetPanels('campaign',true);
  assert.equal(queueReads,1,'The owning DM still reads its durable queue');
});


test('paused native boundary explains the next step without exposing engine tool names',()=>{
  const context={window:{},document:{addEventListener(){}}};
  runFrontend(context,{expose:{pausedQueueQA:['state','sequenceMarkup']}});
  const api=context.window.pausedQueueQA;
  Object.assign(api.state,{activeSessionId:'gm',activeSessionRole:'dm',view:'session',
    bridge:{compose_action_sequence(){}},actionSequence:{session_id:'gm',status:'paused',
      pause_reason:'Required Ruleset decision: prepare_srd_coordinate_opportunity',
      committed_action_ids:['native-move'],steps:[
        {step_id:'first',label:'Walk',status:'committed'},
        {step_id:'next',label:'Walk',status:'pending'}]}});
  const html=api.sequenceMarkup();
  assert.match(html,/Paused for a rules decision the GM settles, such as a Reaction to your move\. Press Execute to carry on\./);
  assert.doesNotMatch(html,/prepare_srd_coordinate_opportunity|Required Ruleset decision/);
  assert.match(html,/Committed/);assert.match(html,/Pending/);
  assert.equal((html.match(/data-sequence-remove=/g)||[]).length,1);
  // Execute asks for the rest after the GM's decision: each step is read and checked again first.
  assert.match(html,/data-sequence-run/,'Execute carries on a queue paused for the GM');
});


function presentationQueue(queue) {
  const context = {window:{},document:{addEventListener(){}}};
  runFrontend(context,{expose:{queuePresentationQA:['state','sequenceMarkup']}});
  const api = context.window.queuePresentationQA;
  Object.assign(api.state,{activeSessionId:'gm',activeSessionRole:'dm',view:'session',
    bridge:{compose_action_sequence(){}},actionSequence:queue});
  return api.sequenceMarkup();
}

test('queue shows a failed pending reason once and never rejudges committed receipts',()=>{
  const reason = "Casting needs this creature's available combat action.";
  const receipt = {status:'committed',action_id:'saved-cast',result:{damage:10}};
  const queue = {session_id:'gm',status:'failed',error:reason,committed_action_ids:['saved-cast'],steps:[
    {step_id:'done',label:'Magic Missile',status:'committed',receipt,
      selection:{target:'guard'},warning:'This committed action is unavailable now.'},
    {step_id:'remaining',label:'Magic Missile',status:'pending',error:reason}]};
  const before = JSON.stringify(queue);
  const html = presentationQueue(queue);
  assert.equal(html.split(reason.replaceAll("'",'&#39;')).length-1,1,'The same native failure belongs to its pending row once');
  const committed = html.match(/<li class="sequence-step sequence-committed">[\s\S]*?<\/li>/)[0];
  assert.match(committed,/Committed/);
  assert.match(committed,/Target: guard/);
  assert.doesNotMatch(committed,/unavailable|Casting needs|data-sequence-remove/);
  assert.match(html,/Review remaining actions/);
  assert.equal(JSON.stringify(queue),before,'Presentation must preserve every saved receipt and queue field');
});

test('queue keeps distinct queue-wide failures and pending-step warnings visible',()=>{
  const html = presentationQueue({session_id:'gm',status:'stale',error:'The campaign changed elsewhere.',steps:[
    {step_id:'remaining',label:'Move',status:'pending',warning:'Review this destination.'}]});
  assert.match(html,/The campaign changed elsewhere\./);
  assert.match(html,/Review this destination\./);
  assert.match(html,/data-sequence-remove=/);
});

test('queue presents a shared native pause explanation once after player wording',()=>{
  const html = presentationQueue({session_id:'gm',status:'paused',
    pause_reason:'Required Ruleset decision: prepare_srd_coordinate_opportunity',steps:[
      {step_id:'remaining',label:'Move',status:'pending',
        warning:'Required Ruleset decision: another_native_decision'}]});
  const reason = 'Paused for a rules decision. Resolve it before continuing.';
  assert.equal(html.split(reason).length-1,1);
  assert.doesNotMatch(html,/prepare_srd_coordinate_opportunity|another_native_decision/);
});


test('committed queue rows suppress later error and warning projections without changing receipts',()=>{
  for (const field of ['error','warning']) {
    const queue = {session_id:'gm',status:'completed',committed_action_ids:['saved-move'],steps:[
      {step_id:'saved',label:'Move',status:'committed',receipt:{action_id:'saved-move',distance:10},
        [field]:'Current movement is unavailable.'}]};
    const before = JSON.stringify(queue);
    const html = presentationQueue(queue);
    assert.match(html,/Committed/);
    assert.doesNotMatch(html,/Current movement is unavailable/);
    assert.equal(JSON.stringify(queue),before);
  }
});

test('queued steps on a map measured in feet read as spells and distances, not coordinates',()=>{
  const context = {window:{},document:{addEventListener(){}}};
  runFrontend(context,{expose:{queueWordsQA:['state','sequenceMarkup']}});
  const api = context.window.queueWordsQA;
  const map = {id:'map',renderer:'coordinate_map',data:{map:{grid:{cell_size:5,unit:'ft'}},entities:[
    {id:'hero',position:[0,0,0],castable_spells:[{spell:'vicious_mockery',label:'Vicious Mockery',slots:['cantrip']}]},
    {id:'wolf',position:[20,0,0],display:{label:'Grey Wolf'}}]}};
  Object.assign(api.state,{activeSessionId:'gm',activeSessionRole:'dm',view:'session',
    bridge:{compose_action_sequence(){}},panelProjection:{surfaces:[map]},actionSequence:{session_id:'gm',status:'ready',steps:[
      {step_id:'cast',label:'Cast a spell',status:'pending',source:{action_id:'cast-spell'},
        selection:{actor:'hero',target:'wolf',spell:'vicious_mockery',slot:'cantrip'}},
      {step_id:'walk',label:'Move',status:'pending',source:{action_id:'move-walk'},
        selection:{actor:'hero',aim_point:[-10,0,0]}},
      {step_id:'again',label:'Move',status:'pending',source:{action_id:'move-walk'},
        selection:{actor:'hero',aim_point:[-10,15,0]}}]}});
  const html = api.sequenceMarkup();
  assert.match(html,/>Cast Vicious Mockery</);
  assert.match(html,/Target: Grey Wolf/);
  assert.match(html,/>Move 10 ft</);
  assert.match(html,/>Move 15 ft</,'A later move starts where the earlier queued move ends');
  assert.match(html,/aria-label="Remove Cast Vicious Mockery"/);
  assert.doesNotMatch(html,/Map point|\[-10/);
});
test('a queued spell says how far its place is from the edge of the circle of its caster, a move how far its middle goes',()=>{
  const context = {window:{},document:{addEventListener(){}}};
  runFrontend(context,{expose:{queueSpanQA:['state','sequenceMarkup']}});
  const api = context.window.queueSpanQA;
  const bodies = {
    'the space it controls':{occupied_space:{status:'declared',diameter:5},footprint:{kind:'box',half_extents:[0.4,0.4]}},
    'the circle it is drawn as':{footprint:{kind:'circle',radius:2.5}}};
  for (const [name,body] of Object.entries(bodies)) {
    const map = {id:'map',renderer:'coordinate_map',data:{map:{grid:{cell_size:5,unit:'ft'}},entities:[{id:'hero',position:[0,0,0],...body}]}};
    Object.assign(api.state,{activeSessionId:'gm',activeSessionRole:'dm',view:'session',
      bridge:{compose_action_sequence(){}},panelProjection:{surfaces:[map]},actionSequence:{session_id:'gm',status:'ready',steps:[
        {step_id:'aim',label:'Burst',status:'pending',source:{action_id:'cast-point'},selection:{actor:'hero',aim_point:[24,7,0]}},
        {step_id:'walk',label:'Move',status:'pending',source:{action_id:'move-walk'},selection:{actor:'hero',aim_point:[3,4.1,0]}},
        {step_id:'near',label:'Burst',status:'pending',source:{action_id:'cast-point'},selection:{actor:'hero',aim_point:[4,4.1,0]}}]}});
    const html = api.sequenceMarkup();
    assert.match(html,/Aimed 22\.5 ft away/,name);
    assert.match(html,/>Move 5\.1 ft</,name);
    assert.match(html,/Aimed 0 ft away/,'inside its own circle');
  }
});
test('the strip says how far the chosen target is, from circle to circle, when the rules give creatures circles',()=>{
  const context = {window:{},document:{addEventListener(){}}};
  runFrontend(context,{expose:{commitDetailQA:['state','mapCommitDetail']}});
  const {state,mapCommitDetail} = context.window.commitDetailQA;
  const space = (diameter) => ({occupied_space:{status:'declared',diameter},footprint:{kind:'box',half_extents:[0.4,0.4]},height:6});
  const detail = (hero,wolf,position) => {
    const surface = {id:'map',renderer:'coordinate_map',data:{map_revision:1,map:{grid:{cell_size:5,unit:'ft'}},entities:[
      {id:'hero',position:[0,0,0],display:{label:'Neri'},...hero},{id:'wolf',position,display:{label:'Grey Wolf'},...wolf}],
      selection:{actor:'hero',target:'wolf'}}};
    state.panelProjection = {surfaces:[surface]};
    return mapCommitDetail(surface,{id:'attack',bindings:{actor:'actor',target:'target'}});
  };
  assert.equal(detail(space(5),space(5),[10,0,0]),'Target: Grey Wolf, 5 ft from Neri');
  assert.equal(detail(space(5),space(10),[7.5,0,0]),'Target: Grey Wolf, beside Neri');
  assert.equal(detail(space(5),space(5),[6,8.1,0]),'Target: Grey Wolf, 5.1 ft from Neri');
  assert.equal(detail(space(5),space(5),[0,0,9]),'Target: Grey Wolf, 3 ft from Neri','the height between them counts');
  assert.equal(detail({},space(5),[10,0,0]),'Target: Grey Wolf','no circle, no number of its own');
});
test('a queued step gives one distance to its target, from where the move queued before it ends',()=>{
  const context = {window:{},document:{addEventListener(){}}};
  runFrontend(context,{expose:{queueGapQA:['state','sequenceMarkup']}});
  const api = context.window.queueGapQA;
  const rows = (space,steps) => {
    const body = {occupied_space:space,footprint:{kind:'box',half_extents:[0.4,0.4]},height:6};
    const map = {id:'map',renderer:'coordinate_map',data:{map:{grid:{cell_size:5,unit:'ft'}},entities:[
      {id:'hero',position:[0,0,0],...body},{id:'wolf',position:[24,7,0],...body}]}};
    Object.assign(api.state,{activeSessionId:'gm',activeSessionRole:'dm',view:'session',
      bridge:{compose_action_sequence(){}},panelProjection:{surfaces:[map]},actionSequence:{session_id:'gm',status:'ready',
        steps:steps.map((step,index) => ({step_id:`s${index}`,label:'Act',status:'pending',...step}))}});
    return [...api.sequenceMarkup().matchAll(/class="sequence-detail">([^<]*)</g)].map((match) => match[1]);
  };
  // The app's own row counts from where the hero stands now.
  const preview = {summary:[{label:'Distance',value:'20 ft'},{label:'Movement cost',value:'5 ft'}]};
  const hit = {source:{action_id:'attack'},selection:{actor:'hero',target:'wolf'},preview};
  const walk = {source:{action_id:'move-walk'},selection:{actor:'hero',aim_point:[18,2,0]},preview};
  const burst = {source:{action_id:'cast-point'},selection:{actor:'hero',aim_point:[24,7,0]},preview};
  const five = {status:'declared',diameter:5};
  assert.deepEqual(rows(five,[hit]),['Target: wolf · 20 ft away · Movement cost: 5 ft']);
  assert.deepEqual(rows(five,[walk,hit,burst]),
    ['Movement cost: 5 ft','Target: wolf · 2.8 ft away · Movement cost: 5 ft','Aimed 5.3 ft away · Movement cost: 5 ft']);
  assert.deepEqual(rows({status:'unavailable'},[hit]),['Target: wolf · Distance: 20 ft · Movement cost: 5 ft'],
    'without circles the app\'s row stays');
});
test('a step naming its actor by participant reference still reads in feet and names the spell',()=>{
  const context = {window:{},document:{addEventListener(){}}};
  runFrontend(context,{expose:{queueRefQA:['state','sequenceMarkup']}});
  const api = context.window.queueRefQA;
  const map = {id:'map',renderer:'coordinate_map',data:{map:{grid:{cell_size:5,unit:'ft'}},entities:[
    {id:'neri',participant_ref:'participant-neri',position:[0,0,0],castable_spells:[{spell:'vicious_mockery',label:'Vicious Mockery',slots:['cantrip']}]}]}};
  Object.assign(api.state,{activeSessionId:'gm',activeSessionRole:'dm',view:'session',
    bridge:{compose_action_sequence(){}},panelProjection:{surfaces:[map]},actionSequence:{session_id:'gm',status:'ready',steps:[
      {step_id:'cast',label:'Cast a spell',status:'pending',source:{action_id:'cast-spell'},
        selection:{actor:'participant-neri',spell:'vicious_mockery',slot:'cantrip'}},
      {step_id:'walk',label:'Move',status:'pending',source:{action_id:'move-walk'},
        selection:{actor:'participant-neri',aim_point:[-10,0,0]}}]}});
  const html = api.sequenceMarkup();
  assert.match(html,/>Cast Vicious Mockery</);
  assert.match(html,/>Move 10 ft</);
  assert.doesNotMatch(html,/Map point|\[-10/);
});
test('a step naming its actor as the map projects it (actor_ref or metadata participant) reads in feet',()=>{
  for (const body of [{id:'body-neri',actor_ref:'neri'},{id:'body-neri',metadata:{participant_ref:'neri'}}]) {
    const context = {window:{},document:{addEventListener(){}}};
    runFrontend(context,{expose:{queueRefQA:['state','sequenceMarkup']}});
    const api = context.window.queueRefQA;
    const map = {id:'map',renderer:'coordinate_map',data:{actor_reference:true,map:{grid:{cell_size:5,unit:'ft'}},entities:[
      {...body,position:[0,0,0],castable_spells:[{spell:'vicious_mockery',label:'Vicious Mockery',slots:['cantrip']}]}]}};
    Object.assign(api.state,{activeSessionId:'gm',activeSessionRole:'dm',view:'session',
      bridge:{compose_action_sequence(){}},panelProjection:{surfaces:[map]},actionSequence:{session_id:'gm',status:'ready',steps:[
        {step_id:'cast',label:'Cast a spell',status:'pending',source:{action_id:'cast-spell'},
          selection:{actor:'neri',spell:'vicious_mockery',slot:'cantrip'}},
        {step_id:'walk',label:'Move',status:'pending',source:{action_id:'move-walk'},
          selection:{actor:'neri',aim_point:[-10,0,0]}}]}});
    const html = api.sequenceMarkup();
    assert.match(html,/>Cast Vicious Mockery</);
    assert.match(html,/>Move 10 ft</);
    assert.doesNotMatch(html,/Map point|\[-10/);
  }
});
test('the queue panel view, which keeps the actor on the step, still reads a move in feet and names the spell',()=>{
  const context = {window:{},document:{addEventListener(){}}};
  runFrontend(context,{expose:{queueViewQA:['state','sequenceMarkup','queueView']}});
  const api = context.window.queueViewQA;
  const map = {id:'map',renderer:'coordinate_map',data:{actor_reference:'participant_ref',map:{grid:{cell_size:5,unit:'ft'}},entities:[
    {id:'participant-neri',actor_ref:'participant-neri',position:[0,0,0],castable_spells:[{spell:'vicious_mockery',label:'Vicious Mockery',slots:['cantrip']}]}]}};
  Object.assign(api.state,{activeSessionId:'gm',activeSessionRole:'dm',view:'session',
    bridge:{compose_action_sequence(){}},panelProjection:{surfaces:[map]},actionSequence:{session_id:'gm',status:'ready',steps:[
      {step_id:'cast',label:'Cast a spell',status:'pending',actor:'participant-neri',source:{kind:'panel',action_id:'cast-spell'},
        selection:{actor:'participant-neri',spell:'vicious_mockery',slot:'cantrip'}},
      {step_id:'walk',label:'Move',status:'pending',actor:'participant-neri',source:{kind:'panel',action_id:'move-walk'},
        selection:{actor:'participant-neri',aim_point:[-10,0,0],map_revision:1}}]}});
  const view = api.queueView();
  assert.equal(view.steps[1].selection.actor, undefined, 'the view drops the selection actor');
  const html = api.sequenceMarkup(new Set(), {queue: view});
  assert.match(html,/>Cast Vicious Mockery</);
  assert.match(html,/>Move 10 ft</);
  assert.doesNotMatch(html,/Map point|\[-10/);
});
test('queued continuous-map points distinguish movement intentions without altering saved selections',()=>{
  const queue={session_id:'gm',status:'ready',steps:[
    {step_id:'first',label:'Move',status:'pending',selection:{actor:'hero',aim_point:[0,1,0],map_revision:7}},
    {step_id:'second',label:'Move',status:'pending',selection:{actor:'hero',aim_point:[0,2,0],map_revision:7}}]};
  const before=JSON.stringify(queue),html=presentationQueue(queue);
  assert.match(html,/Map point: \[0,1,0\]/);assert.match(html,/Map point: \[0,2,0\]/);
  assert.equal(JSON.stringify(queue),before);
});

test('a body the scene labels with a party member id reads as the member, on the map and in the queue',()=>{
  const context = {window:{},document:{addEventListener(){}}};
  runFrontend(context,{expose:{bodyNameQA:['state','sequenceMarkup','bodyName']}});
  const api = context.window.bodyNameQA;
  const party = {id:'party',renderer:'party',data:{participants:[{id:'participant-6528d0e3',data:{name:'Neri Vale'}}],entities:{}}};
  const map = {id:'map',renderer:'coordinate_map',data:{map:{grid:{cell_size:5,unit:'ft'}},entities:[
    {id:'participant-6528d0e3',position:[0,0,0],display:{label:'participant-6528d0e3'}},
    {id:'wolf',position:[5,0,0],display:{label:'Grey Wolf'}},
    {id:'crate',position:[10,0,0]}]}};
  Object.assign(api.state,{activeSessionId:'gm',activeSessionRole:'dm',view:'session',
    bridge:{compose_action_sequence(){}},panelProjection:{surfaces:[party,map]},actionSequence:{session_id:'gm',status:'ready',steps:[
      {step_id:'help',label:'Help',status:'pending',source:{action_id:'help'},selection:{actor:'wolf',target:'participant-6528d0e3'}}]}});
  assert.equal(api.bodyName(map.data.entities[0]),'Neri Vale');
  assert.equal(api.bodyName(map.data.entities[1]),'Grey Wolf');
  assert.equal(api.bodyName(map.data.entities[2]),'crate');
  assert.match(api.sequenceMarkup(),/Target: Neri Vale/);
});
