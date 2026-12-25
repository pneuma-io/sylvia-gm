const {test}=require('node:test');
const assert=require('node:assert/strict');
const { runFrontend } = require('./frontend_sources.cjs');
function harness(queue){
  const context={window:{},document:{addEventListener(){}}};
  runFrontend(context,{expose:{compactQueueQA:['state','sequenceMarkup']}});
  const api=context.window.compactQueueQA;
  Object.assign(api.state,{activeSessionId:'gm',activeSessionRole:'dm',view:'session',
    bridge:{compose_action_sequence(){}},actionSequence:queue});
  return api;
}
const queue=steps=>({session_id:'gm',status:'ready',steps,committed_action_ids:[]});
const step=(id,label,extra={})=>({step_id:id,label,status:'pending',...extra});

test('an empty queue says how to fill it, shows no count and keeps Execute off',()=>{
  const html=harness(null).sequenceMarkup();
  assert.match(html,/class="sequence-empty">Nothing queued\. Choose an action on the map or a panel\.<\/p>/);
  assert.match(html,/<button[^>]*data-sequence-execute[^>]*disabled[^>]*>Execute<\/button>/);
  assert.match(html,/<div class="sequence-heading" hidden>/);
  assert.doesNotMatch(html,/data-sequence-run|<select|End Turn|data-panel-action/);
  assert.match(html,/<ol class="sequence-cards" aria-label="Actions in execution order" ><\/ol>/);
});
test('pending steps move past pending neighbours only, never past what has run',()=>{
  const html=harness(queue([step('a','Move',{status:'committed'}),step('b','Longsword'),step('c','Guard')])).sequenceMarkup();
  const control=(way,id)=>html.match(new RegExp(`<button[^>]*data-sequence-move="${way}" data-sequence-step-id="${id}"[^>]*>`))[0];
  assert.match(control('up','b'),/disabled/,'The first pending step cannot move before a committed one');
  assert.doesNotMatch(control('down','b'),/disabled/);
  assert.doesNotMatch(control('up','c'),/disabled/);
  assert.match(control('down','c'),/disabled/);
  assert.doesNotMatch(html,/data-sequence-step-id="a"/);
  assert.match(html,/aria-label="Move Guard earlier"/);
});
test('wide cards retain declared order and count only uncommitted intentions',()=>{
  const value=queue([step('a','Move',{status:'committed'}),step('b','Longsword'),step('c','Guard')]);
  const before=JSON.stringify(value),html=harness(value).sequenceMarkup();
  assert.match(html,/aria-label="2 queued actions">2</);
  assert.ok(html.indexOf('data-sequence-step="a"')<html.indexOf('data-sequence-step="b"'));
  assert.ok(html.indexOf('data-sequence-step="b"')<html.indexOf('data-sequence-step="c"'));
  assert.equal((html.match(/data-sequence-run/g)||[]).length,1);
  assert.equal((html.match(/data-sequence-remove=/g)||[]).length,2);
  assert.equal(JSON.stringify(value),before);
});
test('target and cost share one short secondary row; target label comes from current panels',()=>{
  const api=harness(queue([step('a','Longsword',{selection:{target:'guard-1'},
    preview:{summary:[{label:'Action cost',value:'1 action'},{label:'Unrelated detail',value:'not needed'}]}})]));
  api.state.panelProjection={surfaces:[{data:{entities:[{id:'guard-1',display:{label:'Guardian'}}]}}]};
  const html=api.sequenceMarkup();
  assert.match(html,/Target: Guardian · Action cost: 1 action/);
  assert.equal((html.match(/class="sequence-detail"/g)||[]).length,1);
  assert.doesNotMatch(html,/Unrelated detail|not needed/);
});
test('failed suffix keeps an accessible compact explanation and existing review control',()=>{
  const value=queue([step('done','Move',{status:'committed'}),step('later','Strike',{error:'The action is already spent.'})]);
  value.status='failed';value.error='The action is already spent.';
  const html=harness(value).sequenceMarkup();
  assert.equal(html.split('The action is already spent.').length-1,1);
  assert.match(html,/<details class="sequence-issue"><summary>Review this action<\/summary>/);
  assert.doesNotMatch(html,/<details[^>]* open/);
  assert.match(html,/data-sequence-reconfirm/);
  assert.doesNotMatch(html,/data-sequence-run/);
});
test('a reaction blocks Execute and keeps its exact saved decision available',()=>{
  const value=queue([step('a','Move',{status:'awaiting_choice'})]);
  value.status='paused';value.pause_summary='Movement Reaction decision: choose whether to react.';
  const html=harness(value).sequenceMarkup();
  assert.match(html,/Awaiting choice/);
  assert.match(html,/Resolve the decision to continue/);
  assert.match(html,/Movement Reaction decision: choose whether to react\./);
  assert.doesNotMatch(html,/data-sequence-run/);
});
test('a settled choice pause is not presented as a decision still to make',()=>{
  // Real TD owner read-back after a movement-trigger-order choice resolved from another window,
  // then the pre-resolution reason the owner stores while the choice is awaited.
  for(const reason of ['Saved commitment recovered; inspect the remaining intentions','Resolve the saved mechanics choice']){
    const resolved=queue([step('a','Move',{status:'committed'})]);
    Object.assign(resolved,{status:'paused',pause_reason:reason});
    const html=harness(resolved).sequenceMarkup();
    assert.doesNotMatch(html,/Resolve the decision to continue/);
    assert.doesNotMatch(html,new RegExp(reason));
    const waiting=queue([step('a','Move',{status:'awaiting_choice'})]);
    Object.assign(waiting,{status:'paused',pause_reason:reason});
    assert.match(harness(waiting).sequenceMarkup(),/Resolve the decision to continue/);
    const later=queue([step('a','Move',{status:'committed'}),step('b','Aim')]);
    Object.assign(later,{status:'paused',pause_reason:reason});
    assert.match(harness(later).sequenceMarkup(),/Resolve the decision to continue/);
  }
  // A turn boundary is not a settled choice; it keeps its explanation.
  const boundary=queue([step('a','End turn',{status:'committed'})]);
  Object.assign(boundary,{status:'paused',pause_reason:'Native action reached a control or turn boundary'});
  assert.match(harness(boundary).sequenceMarkup(),/Resolve the decision to continue/);
});

test('only newly queued cards request entrance motion on a panel refresh',()=>{
  const api=harness(queue([step('a','Move'),step('b','Strike')]));
  assert.equal((api.sequenceMarkup(new Set(['a'])).match(/data-sequence-enter/g)||[]).length,1);
  assert.equal((api.sequenceMarkup(new Set(['a','b'])).match(/data-sequence-enter/g)||[]).length,0);
});
test('after a fight a target keeps its name from the campaign creatures, and a raw id reads as words',()=>{
  const api=harness(queue([step('a','Vicious Mockery',{status:'committed',selection:{target:'mill-rat-far'}}),
    step('b','Shove',{selection:{target:'cellar-door'}})]));
  api.state.panelProjection={surfaces:[{data:{entities:{'mill-rat-far':{name:'Giant Rat (gray)'}}}}]};
  const html=api.sequenceMarkup();
  assert.match(html,/Target: Giant Rat \(gray\)/);
  assert.match(html,/Target: Cellar Door/);
  assert.doesNotMatch(html,/mill-rat-far<|Target: cellar-door/);
});
test('generic ruleset costs and labels render without a D&D-specific adapter',()=>{
  const value=queue([step('a','Hack terminal',{actor:'pilot',actor_name:'Pilot',selection:{target:'Relay'},
    preview:{summary:[{label:'Energy cost',value:'2 charges'}]}}),step('b','Hold course',{actor:'navigator',actor_name:'Navigator'})]);
  const html=harness(value).sequenceMarkup();
  assert.match(html,/Hack terminal/);assert.match(html,/Pilot · Target: Relay · Energy cost: 2 charges/);
  assert.doesNotMatch(html,/spell slot|sylvia\.srd/);
});
test('untrusted labels and targets are escaped in card text and accessible removal names',()=>{
  const html=harness(queue([step('a','<img src=x onerror=bad>',{selection:{target:'"<script>bad</script>'}})])).sequenceMarkup();
  assert.doesNotMatch(html,/<img|<script|onerror="bad"/);
  assert.match(html,/aria-label="Remove &lt;img/);
  assert.match(html,/Target: &quot;&lt;script&gt;/);
});

test('single-actor cards reserve their secondary line for target and declared distance',()=>{
  const api=harness(queue([step('a','Strike',{actor:'pilot',actor_name:'Pilot',selection:{target:'Relay'},
    preview:{summary:[{label:'Distance',value:'5 ft'}]}})]));
  const html=api.sequenceMarkup();
  assert.match(html,/title="Pilot: Strike"/);
  assert.match(html,/Target: Relay · Distance: 5 ft/);
  assert.doesNotMatch(html,/Pilot · Target/);
  assert.match(html,/aria-label="Step 1: Pending"/);
});

// The line under the map says what waits in the queue (#1381). It kept the words of an older press,
// such as "End turn", when the next step came from another panel or a tile.
const noteHarness=(steps,queueNote)=>{
  const context={window:{},document:{addEventListener(){}}};
  runFrontend(context,{expose:{queueNoteQA:['state','queueNoteMarkup']}});
  const api=context.window.queueNoteQA;
  Object.assign(api.state,{activeSessionId:'gm',activeSessionRole:'dm',actionSequence:queue(steps),queueNote});
  return api;
};
const line=(api,surface)=>/<span>([^<]*)<\/span>/.exec(api.queueNoteMarkup(surface))?.[1]??'';
const map={id:'map',renderer:'coordinate_map'},inventory={id:'inventory',renderer:'inventory'};
const ended={operationId:'end',surfaceId:'map',text:'Queued End turn'};

test('the map names the step that waits, never the last turn\'s final press',()=>{
  const ran=step('end','End combat turn',{status:'committed'});
  assert.equal(line(noteHarness([ran,step('a','Melee (Str)')],ended),map),'Queued Melee (Str) · 1 waiting in the queue.');
  assert.equal(line(noteHarness([step('a','Cast',{selection:{spell:'magic_missile'}})],ended),map),
    'Queued Cast Magic Missile · 1 waiting in the queue.');
  assert.equal(line(noteHarness([step('a','Melee (Str)')],null),map),'Queued Melee (Str) · 1 waiting in the queue.');
  assert.equal(line(noteHarness([ran],ended),map),'');
});
test('a press in another panel is named there and on the map, in its own words',()=>{
  const press={operationId:'set',surfaceId:'inventory',text:'Queued a switch to the Ranged set'};
  const api=noteHarness([step('set','Use ranged'),step('b','Dash')],press);
  for(const surface of [map,inventory]) assert.equal(line(api,surface),'Queued a switch to the Ranged set · 2 waiting in the queue.');
  assert.equal(line(api,{id:'party',renderer:'party'}),'');
  api.state.actionSequence.steps[0].status='committed';
  assert.equal(line(api,inventory),'');
  assert.equal(line(api,map),'Queued Dash · 1 waiting in the queue.');
});
test('another session\'s queue is never named',()=>{
  const api=noteHarness([step('a','Dash')],null);
  api.state.activeSessionId='other';
  assert.equal(line(api,map),'');
});
