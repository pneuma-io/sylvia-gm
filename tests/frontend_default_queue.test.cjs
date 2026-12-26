const {test}=require('node:test');
const assert=require('node:assert/strict');
const path=require('node:path');
const {webcrypto}=require('node:crypto');
const { runFrontend } = require('./frontend_sources.cjs');
const root=process.env.SYLVIA_QA_SOURCE||path.join(__dirname,'..');
const plain=value=>JSON.parse(JSON.stringify(value));
const defer=()=>{let resolve;const promise=new Promise(done=>resolve=done);return {promise,resolve};};
function harness(){
  const ctx={window:{},crypto:webcrypto,document:{addEventListener(){},getElementById:()=>({textContent:'',hidden:false})},
    localStorage:{getItem:()=>null},console,setTimeout,clearTimeout};
  ctx.window.responses=[];
  runFrontend(ctx,{expose:{defaultQueueQA:['state','ensureSessionActivity','sequenceMarkup','sequenceModeActive',
    'appendQueuedAction','flushQueuedActions','editQueuedActions','dispatchPanelWindowRequest','wireSequence']},
  inject:[['renderRulesetPanels','renderRulesetPanels=async(...args)=>{(window.renders||=[]).push(JSON.stringify(args));};'],['refreshSelectedCampaign','refreshSelectedCampaign=async()=>{};'],
    ['submitInput','submitInput=async(text,options)=>{window.responses.push({text,options});window.onRespond?.();};']]});
  const api=ctx.window.defaultQueueQA,reads=[],compositions=[],executions=[];
  let saved=null,revision=3;
  Object.assign(api.state,{activeCampaignId:'campaign',activeSessionId:'gm',activeSessionRole:'dm',
    activeSnapshot:{revision},view:'session',panelProjection:{surfaces:[{id:'map',actions:[{id:'move',available:true}]}]}});
  api.ensureSessionActivity({sessionId:'gm',sessionRole:'dm',campaignId:'campaign'});
  api.state.bridge={
    action_sequence:async command=>{reads.push(plain(command));return saved&&plain(saved);},
    snapshot:async()=>({revision}),
    compose_action_sequence:async command=>{
      assert.equal(command.expected_version,command.sequence_id===saved?.sequence_id?saved?.version||0:0);
      compositions.push(plain(command));
      // Like the owner, a committed step keeps its record; every other step is pending again.
      const kept=command.sequence_id===saved?.sequence_id?saved.steps.filter(step=>step.status==='committed'):[];
      saved={...plain(command),version:command.expected_version+1,status:'ready',confirmation:'consent',
        steps:plain(command.steps).map(step=>kept.find(old=>old.step_id===step.step_id)||({...plain(step),label:step.source.action_id||'Card',status:'pending',
          response_policy:step.source.action_id==='end-turn'?'automatic':'on_request'})),committed_action_ids:[]};
      return plain(saved);
    },
    execute_action_sequence:async command=>{
      executions.push(plain(command));revision++;
      saved={...saved,version:saved.version+1,status:'completed',
        steps:saved.steps.map(step=>({...step,status:'committed',receipt:{action_id:'saved-'+step.step_id,status:'committed'}})),
        committed_action_ids:saved.steps.map(step=>'saved-'+step.step_id)};
      return plain(saved);
    },
    campaign_panels:async()=>({campaign_id:'campaign',surfaces:[]}),
  };
  const action=(id,operation=id)=>({source:{kind:'panel',surface_id:'map',action_id:id},selection:null,operation_id:operation});
  return {api,action,reads,compositions,executions,responses:ctx.window.responses,win:ctx.window,
    saved:()=>saved,setSaved:value=>saved=plain(value)};
}

test('manual queue is the default without an opt-in checkbox; Builder stays excluded',()=>{
  const h=harness();assert.equal(h.api.sequenceModeActive(),true);
  assert.doesNotMatch(h.api.sequenceMarkup(),/data-sequence-mode|type="checkbox"/);
  assert.match(h.api.sequenceMarkup(),/Game panel actions|Queued actions/);
  h.api.state.activeSessionRole='builder';assert.equal(h.api.sequenceModeActive(),false);
  assert.equal(h.api.sequenceMarkup(),'');
});
test('manual intention composition has no native execution or narration',async()=>{
  const h=harness();await h.api.appendQueuedAction(h.action('attack'));
  assert.equal(h.compositions.length,1);assert.equal(h.executions.length,0);assert.equal(h.responses.length,0);
  assert.equal(h.saved().steps[0].source.action_id,'attack');
});
test('rapid selections preserve click order and fresh queue versions',async()=>{
  const h=harness(),gate=defer(),original=h.api.state.bridge.snapshot;
  let calls=0;h.api.state.bridge.snapshot=async()=>{if(++calls===1)await gate.promise;return original();};
  const first=h.api.appendQueuedAction(h.action('attack')),second=h.api.appendQueuedAction(h.action('move'));
  await new Promise(setImmediate);assert.equal(h.compositions.length,0);gate.resolve();await Promise.all([first,second]);
  assert.deepEqual(h.saved().steps.map(step=>step.source.action_id),['attack','move']);
  assert.deepEqual(h.compositions.map(value=>value.expected_version),[0,1]);
});
test('explicit execute drains prior selections and requests exactly one saved response',async()=>{
  const h=harness();const a=h.api.appendQueuedAction(h.action('attack')),b=h.api.appendQueuedAction(h.action('move'));
  const run=h.api.flushQueuedActions();await Promise.all([a,b,run]);
  assert.deepEqual(h.saved().steps.map(step=>step.source.action_id),['attack','move']);
  assert.equal(h.executions.length,1);assert.equal(h.responses.length,1);
  assert.equal(h.responses[0].text,'');assert.equal(h.responses[0].options.playerAction.automatic,false);
  assert.equal(h.responses[0].options.playerAction.actionId,h.saved().committed_action_ids.at(-1));
});
test('turn-end drains earlier appends and duplicate operation cannot append or execute twice',async()=>{
  const h=harness(),gate=defer(),snapshot=h.api.state.bridge.snapshot;
  h.api.state.bridge.snapshot=async()=>{await gate.promise;return snapshot();};
  const a=h.api.appendQueuedAction(h.action('attack'));
  const end=h.api.appendQueuedAction(h.action('end-turn','end-operation'),{flush:true});
  const duplicate=h.api.appendQueuedAction(h.action('end-turn','end-operation'),{flush:true});
  await assert.rejects(h.api.appendQueuedAction(h.action('late')),/execut|finishing|queued/i);
  gate.resolve();await Promise.all([a,end,duplicate]);
  assert.deepEqual(h.saved().steps.map(step=>step.source.action_id),['attack','end-turn']);
  assert.equal(h.executions.length,1);assert.equal(h.responses.length,1);
});
// The owner runs pending steps in order and stops at a refusal: that step keeps its reason and the rest stay pending.
function refusing(h,refused,reason){
  h.api.state.bridge.execute_action_sequence=async command=>{
    h.executions.push(plain(command));const q=h.saved();let stopped=false;
    const steps=q.steps.map(step=>{
      if(step.status==='committed'||stopped)return step;
      if(refused(step)){stopped=true;return {...step,status:'pending',error:reason};}
      return {...step,status:'committed',receipt:{action_id:'saved-'+step.step_id,status:'committed'}};
    });
    const result={...q,version:q.version+1,status:stopped?'failed':'completed',error:stopped?reason:null,steps,
      committed_action_ids:steps.filter(step=>step.status==='committed').map(step=>'saved-'+step.step_id)};
    h.setSaved(result);return plain(result);
  };
}
// A step its Ruleset marks, as the owner composes it: the mark is on the step, true or false.
function marking(h,marks){
  const compose=h.api.state.bridge.compose_action_sequence;
  h.api.state.bridge.compose_action_sequence=async command=>{
    const queue=await compose(command);
    queue.steps=queue.steps.map(step=>step.source.action_id in marks&&step.status!=='committed'
      ?{...step,runs_at_once:marks[step.source.action_id]}:step);
    h.setSaved(queue);return plain(queue);
  };
}
test('a marked action on its own runs as it is pressed, asks nobody for a story and leaves the queue empty',async()=>{
  const h=harness();marking(h,{sails:true});
  await h.api.appendQueuedAction(h.action('sails'));
  assert.equal(h.executions.length,1);
  assert.equal(h.executions[0].at_once_step_id,'sails','the owner is asked for that one step');
  assert.equal(h.responses.length,0,'no reply is asked for');
  h.api.state.actionSequence=h.api.state.actionSequence&&{...h.api.state.actionSequence,session_id:'gm'};
  const html=h.api.sequenceMarkup();
  assert.match(html,/Nothing queued/);assert.doesNotMatch(html,/sequence-step /);
  assert.doesNotMatch(html,/data-sequence-run/,'Execute has nothing to run');
  // The reply the owner still offers for that action isn't one the player has to press for.
  Object.assign(h.api.state.panelProjection,{campaign_id:'campaign',response_action:{action_id:'saved-sails',available:true}});
  assert.doesNotMatch(h.api.sequenceMarkup(),/data-sequence-run/);
});
// The reply to a change that ran at once stays on offer. Taking the next action out again leaves nothing to press for.
test('after an action that ran at once, queueing another and taking it out again leaves Execute off',async()=>{
  const h=harness();marking(h,{sails:true});
  const shown=()=>{h.api.state.actionSequence={...h.saved(),session_id:'gm'};return h.api.sequenceMarkup();};
  await h.api.appendQueuedAction(h.action('sails'));
  Object.assign(h.api.state.panelProjection,{campaign_id:'campaign',response_action:{action_id:'saved-sails',available:true}});
  assert.doesNotMatch(shown(),/data-sequence-run/);
  await h.api.appendQueuedAction(h.action('attack'));
  assert.match(shown(),/data-sequence-run/,'Execute can run the queued action');
  await h.api.editQueuedActions(steps=>steps.filter(step=>step.step_id!=='attack'));
  assert.deepEqual(h.saved().steps,[]);
  assert.match(shown(),/Nothing queued/);assert.doesNotMatch(shown(),/data-sequence-run/);
  assert.equal(h.responses.length,0);
});
test('Execute still asks for a story that never came while its actions are listed',async()=>{
  const h=harness();
  await h.api.appendQueuedAction(h.action('attack'),{flush:true});
  h.api.state.actionSequence={...h.saved(),session_id:'gm'};
  Object.assign(h.api.state.panelProjection,{campaign_id:'campaign',response_action:{action_id:'saved-attack',available:true}});
  assert.match(h.api.sequenceMarkup(),/data-sequence-run/);
});
test('an action marked false, or not marked, waits in the queue as before',async()=>{
  for(const marks of [{sails:false},{}]){
    const h=harness();marking(h,marks);
    await h.api.appendQueuedAction(h.action('sails'));
    assert.equal(h.executions.length,0);assert.equal(h.saved().steps[0].status,'pending');
  }
});
test('a marked action waits behind one already queued, and Execute runs both with one story',async()=>{
  const h=harness();marking(h,{sails:true});
  await h.api.appendQueuedAction(h.action('move'));await h.api.appendQueuedAction(h.action('sails'));
  assert.equal(h.executions.length,0);
  assert.deepEqual(h.saved().steps.map(step=>step.status),['pending','pending']);
  await h.api.flushQueuedActions();
  assert.equal(h.executions.length,1);assert.equal('at_once_step_id' in h.executions[0],false);
  assert.equal(h.responses.length,1);
});
test('when the owner finds that a marked action no longer runs at once, it stays queued',async()=>{
  const h=harness();marking(h,{sails:true});
  h.api.state.bridge.execute_action_sequence=async command=>{h.executions.push(plain(command));return plain(h.saved());};
  await h.api.appendQueuedAction(h.action('sails'));
  assert.equal(h.executions.length,1);assert.equal(h.responses.length,0);
  assert.equal(h.saved().steps[0].status,'pending');
  h.api.state.actionSequence={...h.api.state.actionSequence,session_id:'gm'};
  assert.match(h.api.sequenceMarkup(),/data-sequence-run/,'Execute can run it');
});
test('a refused first step is dropped with what follows, and a queued End turn still ends the turn',async()=>{
  const h=harness();refusing(h,step=>step.source.action_id==='cast',"Casting needs this creature's available combat action.");
  await h.api.appendQueuedAction({...h.action('cast'),selection:{spell:'dissonant_whispers'}});
  await h.api.appendQueuedAction(h.action('move'));
  await h.api.appendQueuedAction(h.action('end-turn'),{flush:true});
  assert.equal(h.executions.length,2,'the refused run, then the turn end on its own');
  const saved=h.saved();
  assert.deepEqual(saved.steps.map(step=>[step.source.action_id,step.status]),[['end-turn','committed']]);
  assert.equal(saved.status,'completed');
  assert.equal(h.responses.length,1,'the ended turn is narrated once');
  assert.equal(h.responses[0].options.playerAction.actionId,'saved-'+saved.steps[0].step_id);
  assert.equal(h.api.state.queueDropNote.text,
    "Not done: Cast Dissonant Whispers. Casting needs this creature's available combat action. Also not done: move. Your turn still ends.");
  assert.match(h.api.sequenceMarkup(),/class="sequence-dropped" role="status">Not done: Cast Dissonant Whispers\./);
  // The next choice starts a fresh queue and clears the note.
  await h.api.appendQueuedAction(h.action('attack'));
  assert.equal(h.api.state.queueDropNote,null);
  assert.doesNotMatch(h.api.sequenceMarkup(),/sequence-dropped/);
});
test('Execute drops a refused middle step and the step after it, keeps the first, and leaves the turn open',async()=>{
  const h=harness();refusing(h,step=>step.source.action_id==='cast','No spell slots of that level left.');
  for(const id of ['move','cast','attack'])await h.api.appendQueuedAction(id==='cast'?{...h.action(id),selection:{spell:'cure_wounds'}}:h.action(id));
  await h.api.flushQueuedActions();
  assert.equal(h.executions.length,1,'nothing runs past the refusal and no turn end is invented');
  const saved=h.saved();
  assert.deepEqual(saved.steps.map(step=>[step.source.action_id,step.status]),[['move','committed']]);
  assert.equal(saved.status,'ready');
  assert.equal(h.responses.length,1,'the move that happened is narrated once');
  assert.equal(h.responses[0].options.playerAction.actionId,'saved-'+saved.steps[0].step_id);
  assert.equal(h.api.state.queueDropNote.text,'Not done: Cast Cure Wounds. No spell slots of that level left. Also not done: attack.');
  const html=h.api.sequenceMarkup();
  assert.match(html,/Not done: Cast Cure Wounds/);
  assert.doesNotMatch(html,/data-sequence-run/,'nothing is left for Execute');
  assert.doesNotMatch(html,/data-sequence-reconfirm/,'no stopped queue to review');
});
test('a label containing end and turn cannot send an unrelated step after a refusal',async()=>{
  const h=harness();refusing(h,step=>step.source.action_id==='cast','No slots left.');
  await h.api.appendQueuedAction(h.action('cast'));
  await h.api.appendQueuedAction(h.action('defend-this-turn'));
  await h.api.flushQueuedActions();
  assert.equal(h.executions.length,1);
  assert.deepEqual(h.saved().steps,[]);
  assert.equal(h.responses.length,0);
});
test('an End turn the rules refuse is reported once and not tried again',async()=>{
  const h=harness();refusing(h,step=>step.source.action_id==='end-turn','Resolve the reaction first.');
  await h.api.appendQueuedAction(h.action('attack'));
  await h.api.appendQueuedAction(h.action('end-turn'),{flush:true});
  assert.equal(h.executions.length,1);
  assert.equal(h.api.state.queueDropNote.text,'Not done: end-turn. Resolve the reaction first.');
  assert.deepEqual(h.saved().steps.map(step=>[step.source.action_id,step.status]),[['attack','committed']]);
});
test('a refusal while ending the turn keeps the first note and adds the second',async()=>{
  const h=harness();refusing(h,step=>step.source.action_id!=='move','Not now.');
  await h.api.appendQueuedAction(h.action('cast'));
  await h.api.appendQueuedAction(h.action('end-turn'),{flush:true});
  assert.equal(h.executions.length,2,'one try to end the turn, never a loop');
  assert.equal(h.api.state.queueDropNote.text,'Not done: cast. Not now. Not done: end-turn. Not now.');
  assert.deepEqual(h.saved().steps,[]);
});
test('native turn boundary after the final requested action still narrates committed results once',async()=>{
  const h=harness(),execute=h.api.state.bridge.execute_action_sequence;
  h.api.state.bridge.execute_action_sequence=async c=>({...await execute(c),status:'paused',pause_reason:'Native action reached a control or turn boundary'});
  await h.api.appendQueuedAction(h.action('end-turn'),{flush:true});
  assert.equal(h.responses.length,1);assert.equal(h.executions.length,1);
});
test('navigation during a queue read cannot compose or overwrite the selected session',async()=>{
  const h=harness(),gate=defer();h.api.state.bridge.action_sequence=async()=>{await gate.promise;return null;};
  const pending=h.api.appendQueuedAction(h.action('attack'));
  await new Promise(setImmediate);h.api.state.activeSessionId='other';gate.resolve();
  await assert.rejects(pending,/session|selected/i);assert.equal(h.compositions.length,0);
  assert.equal(h.api.state.actionSequence,undefined);
});
test('navigation after native execute never sends narration into the new session',async()=>{
  const h=harness(),execute=h.api.state.bridge.execute_action_sequence;
  h.api.state.bridge.execute_action_sequence=async command=>{const q=await execute(command);h.api.state.activeSessionId='other';return q;};
  await h.api.appendQueuedAction(h.action('attack'));await assert.rejects(h.api.flushQueuedActions(),/session|selected/i);
  assert.equal(h.responses.length,0);assert.equal(h.executions.length,1);
});
test('detached and main selections share one queue; moved panels cannot submit',async()=>{
  const h=harness(),scope={campaign_id:'campaign',session_id:'gm',current:()=>true,owns:id=>id==='map'};
  const command={campaign_id:'campaign',session_id:'gm',surface_id:'map',panel_action_id:'move',operation_id:'detached-move',selection:null};
  await Promise.all([h.api.appendQueuedAction(h.action('attack')),h.api.dispatchPanelWindowRequest('queue_panel_action',command,scope)]);
  await h.api.dispatchPanelWindowRequest('queue_panel_action',command,scope);
  assert.deepEqual(h.saved().steps.map(step=>step.source.action_id),['attack','move']);
  assert.equal(h.executions.length,0);assert.equal(h.responses.length,0);
  await assert.rejects(h.api.dispatchPanelWindowRequest('queue_panel_action',{...command,surface_id:'foreign'},scope),/panel|moved/i);
});
test('detached ownership is rechecked when an accepted request reaches the lane',async()=>{
  const h=harness(),gate=defer(),snapshot=h.api.state.bridge.snapshot;let owned=true;
  h.api.state.bridge.snapshot=async()=>{await gate.promise;return snapshot();};
  const a=h.api.appendQueuedAction(h.action('attack'));
  const queued=h.api.dispatchPanelWindowRequest('queue_panel_action',{campaign_id:'campaign',session_id:'gm',surface_id:'map',panel_action_id:'move',operation_id:'child',selection:null},
    {campaign_id:'campaign',session_id:'gm',current:()=>true,owns:()=>owned});
  owned=false;gate.resolve();await a;await assert.rejects(queued,/panel|moved/i);
  assert.deepEqual(h.saved().steps.map(s=>s.source.action_id),['attack']);
});
test('Builder cannot enter the main-owned queue APIs',async()=>{
  const h=harness();h.api.state.activeSessionRole='builder';
  await assert.rejects(h.api.appendQueuedAction(h.action('attack')),/session|DM|selected/i);
  assert.equal(h.reads.length,0);assert.equal(h.compositions.length,0);
});

test('explicit execute describes only a confirmed failed prefix and drops the refused suffix with a note',async()=>{
  const h=harness();h.api.state.bridge.execute_action_sequence=async command=>{
    h.executions.push(plain(command));const q=h.saved();
    const result={...q,status:'failed',steps:q.steps.map((s,i)=>({...s,status:i===0?'committed':'pending'})),committed_action_ids:['native-first-only']};
    h.setSaved(result);return result;
  };
  await h.api.appendQueuedAction(h.action('first'));await h.api.appendQueuedAction(h.action('unaffordable'));
  await h.api.flushQueuedActions();
  assert.equal(h.executions.length,1);assert.equal(h.responses.length,1);
  assert.equal(h.responses[0].options.playerAction.actionId,'native-first-only');
  assert.deepEqual(h.saved().steps.map(step=>step.source.action_id),['first']);
  assert.match(h.api.state.queueDropNote.text,/^Not done: unaffordable\./);
});
test('a move already told is not told again when the next queued action is refused',async()=>{
  const h=harness();
  h.api.state.bridge.execute_action_sequence=async command=>{
    h.executions.push(plain(command));const q=h.saved(),first=h.executions.length===1;
    const result={...q,version:q.version+1,status:first?'paused':'failed',
      pause_reason:first?'Native action reached a control or turn boundary':null,
      steps:q.steps.map((step,index)=>({...step,status:index===0?'committed':'pending'})),committed_action_ids:['the-move']};
    h.setSaved(result);return plain(result);
  };
  await h.api.appendQueuedAction(h.action('move'));await h.api.flushQueuedActions();
  assert.deepEqual(h.responses.map(({options})=>options.playerAction.actionId),['the-move']);
  await h.api.appendQueuedAction(h.action('out-of-reach'));await h.api.flushQueuedActions();
  assert.equal(h.executions.length,2);
  assert.equal(h.responses.length,1);
  assert.match(h.api.state.queueDropNote.text,/^Not done: out-of-reach\./);
});
test('explicit execute narrates an entirely committed native boundary with on-request policy',async()=>{
  const h=harness(),execute=h.api.state.bridge.execute_action_sequence;
  h.api.state.bridge.execute_action_sequence=async command=>({...await execute(command),status:'paused',pause_reason:'Native action reached a control or turn boundary'});
  await h.api.appendQueuedAction(h.action('legacy-boundary'));
  await h.api.flushQueuedActions();
  assert.equal(h.responses.length,1);assert.equal(h.responses[0].options.playerAction.automatic,false);
});

test('automatic End Turn response resumes required native lifecycle after all requested steps commit',async()=>{
  const h=harness(),execute=h.api.state.bridge.execute_action_sequence;
  h.api.state.bridge.execute_action_sequence=async command=>({...await execute(command),
    status:'paused',pause_reason:'Required Ruleset decision: advance_combat_encounter_turn'});
  await h.api.appendQueuedAction(h.action('attack'));
  await h.api.appendQueuedAction(h.action('end-turn'),{flush:true});
  assert.equal(h.executions.length,1);assert.equal(h.responses.length,1);
  assert.deepEqual(h.saved().steps.map(step=>step.status),['committed','committed']);
  assert.equal(h.responses[0].options.playerAction.actionId,h.saved().committed_action_ids.at(-1));
  await h.api.flushQueuedActions();
  assert.equal(h.executions.length,1);assert.equal(h.responses.length,1);
});

test('fully committed automatic queue does not present its historical pause as an unresolved decision',async()=>{
  const h=harness(),execute=h.api.state.bridge.execute_action_sequence;
  h.api.state.bridge.execute_action_sequence=async command=>{const result={...await execute(command),
    status:'paused',pause_reason:'Required Ruleset decision: advance_combat_encounter_turn'};h.setSaved(result);return result;};
  await h.api.appendQueuedAction(h.action('attack'));
  await h.api.appendQueuedAction(h.action('end-turn'),{flush:true});
  assert.match(h.api.sequenceMarkup(),/aria-label="0 queued actions">0</);
  assert.equal((h.api.sequenceMarkup().match(/sequence-committed/g)||[]).length,2);
  assert.doesNotMatch(h.api.sequenceMarkup(),/data-sequence-run/);
  assert.doesNotMatch(h.api.sequenceMarkup(),/Paused|Ask Sylvia|Resolve .*decision/);
  assert.equal(h.saved().status,'paused');
});

test('next intention starts a distinct queue after an automatic committed boundary without carrying old actions',async()=>{
  const h=harness(),execute=h.api.state.bridge.execute_action_sequence;
  h.api.state.bridge.execute_action_sequence=async command=>{const result={...await execute(command),
    status:'paused',pause_reason:'Required Ruleset decision: advance_combat_encounter_turn'};h.setSaved(result);return result;};
  await h.api.appendQueuedAction(h.action('attack'));
  await h.api.appendQueuedAction(h.action('end-turn'),{flush:true});
  const previous=plain(h.saved());await h.api.appendQueuedAction(h.action('next-turn-move'));
  assert.notEqual(h.saved().sequence_id,previous.sequence_id);
  assert.deepEqual(h.saved().steps.map(s=>s.source.action_id),['next-turn-move']);
  assert.equal(h.saved().expected_version,0);assert.equal(h.executions.length,1);assert.equal(h.responses.length,1);
  assert.deepEqual(previous.steps.map(s=>s.status),['committed','committed']);
});
// The GM's narration of a queued End turn begins a newer activity for the same session; the queue
// still redraws that session's controls when it finishes, and never a session the player left.
for(const away of [false,true])test(`a queued End turn redraws the controls after the GM's turn${away?', but not for a session left':''}`,async()=>{
  const h=harness();
  h.win.onRespond=()=>{
    const s=h.api.state;s.sessionActivities.set('gm',{...s.sessionActivities.get('gm')});
    if(away)s.activeSessionId='other';
    h.win.renders=[];
  };
  await h.api.appendQueuedAction(h.action('end-turn'),{flush:true});
  assert.equal(h.responses.length,1);
  assert.equal(JSON.stringify(h.win.renders),JSON.stringify(away?[]:['["campaign",true]']));
});

// A move away from an enemy draws its Reaction: the owner commits the move, then pauses the run for a
// decision only the GM makes. The map then has a new revision, and a step chosen on the old one is
// refused at composition until it is read against the current map.
const GATE='Complete or cancel the saved movement before another player action.';
function reacting(h,{lost=()=>false,refuse=()=>''}={}){
  const world={map:1,reaction:false};const compose=h.api.state.bridge.compose_action_sequence;
  h.api.state.bridge.compose_action_sequence=async command=>{
    const known=h.saved()?.sequence_id===command.sequence_id?h.saved().steps:[];
    for(const step of command.steps){
      if(known.some(old=>old.step_id===step.step_id&&old.status==='committed'))continue;
      if((step.selection&&'map_revision' in step.selection&&step.selection.map_revision!==world.map)||lost(step))
        throw new Error('Panel action selection is invalid');
    }
    const result=await compose(command);
    // While the Reaction is unsettled the rules warn every step to come of the same gate.
    for(const step of result.steps)if(step.status!=='committed')step.warning=world.reaction?GATE:refuse(step)||null;
    h.setSaved(result);return plain(result);
  };
  h.api.state.bridge.campaign_panels=async()=>({campaign_id:'campaign',surfaces:[{id:'map',data:{map_revision:world.map}}]});
  h.api.state.bridge.execute_action_sequence=async command=>{
    h.executions.push(plain(command));const q=h.saved();let paused=false,refused=false;
    // A step chosen on a map that has changed since is refused as a whole: the campaign changed.
    if(q.steps.some(step=>step.status!=='committed'&&step.selection?.map_revision!==undefined&&step.selection.map_revision!==world.map)){
      const stale={...q,version:q.version+1,status:'stale',error:'Campaign changed outside this sequence. The queued actions were not run.'};
      h.setSaved(stale);return plain(stale);
    }
    const steps=q.steps.map(step=>{
      if(step.status==='committed'||paused||refused)return step;
      if(world.reaction){refused=true;return {...step,status:'failed',error:GATE};}
      if(refuse(step)){refused=true;return {...step,status:'failed',error:refuse(step)};}
      if(step.source.action_id==='move'){world.map++;world.reaction=true;paused=true;}
      return {...step,status:'committed',receipt:{action_id:'saved-'+step.step_id,status:'committed'}};
    });
    const result={...q,version:q.version+1,status:paused?'paused':refused?'failed':'completed',
      pause_reason:paused?'Required Ruleset decision: prepare_srd_coordinate_opportunity':null,
      pause_summary:paused?'Resolve Movement Reaction decision before continuing queued actions.':null,
      steps,committed_action_ids:steps.filter(step=>step.status==='committed').map(step=>'saved-'+step.step_id)};
    h.setSaved(result);return plain(result);
  };
  // The GM's answer settles the Reaction, and its narration begins a newer activity for the session.
  h.win.onRespond=()=>{world.reaction=false;const s=h.api.state;s.sessionActivities.set('gm',{...s.sessionActivities.get('gm')});};
  return world;
}
const mapped=(id,selection)=>({source:{kind:'panel',surface_id:'map',action_id:id},selection:{...selection,map_revision:1},operation_id:id});
test('a queued move that draws a Reaction: the GM settles it, then the attack and End turn carry on',async()=>{
  const h=harness(),world=reacting(h);
  await h.api.appendQueuedAction(mapped('move',{actor:'hero',destination:[25,25,0]}));
  await h.api.appendQueuedAction(mapped('attack',{actor:'hero',target:'warden'}));
  await h.api.appendQueuedAction(h.action('end-turn'),{flush:true});
  assert.equal(world.reaction,false);assert.equal(h.executions.length,2,'the move, then the rest after the GM');
  assert.deepEqual(h.saved().steps.map(step=>[step.source.action_id,step.status]),
    [['move','committed'],['attack','committed'],['end-turn','committed']]);
  assert.equal(h.saved().status,'completed');
  assert.equal(h.compositions.at(-1).steps[1].selection.map_revision,2,'the attack is read against the map after the move');
  assert.deepEqual(h.responses.map(response=>response.options.playerAction.actionId),
    ['saved-move',h.saved().committed_action_ids.at(-1)],'the GM answers the move, then the ended turn');
  assert.doesNotMatch(h.api.sequenceMarkup(),/Resolve .*decision|data-sequence-reconfirm/);
});
test('Review remaining actions reads a step chosen before the move against the current map',async()=>{
  const h=harness();reacting(h);h.win.onRespond=null;
  await h.api.appendQueuedAction(mapped('move',{actor:'hero',destination:[25,25,0]}));
  await h.api.appendQueuedAction(mapped('attack',{actor:'hero',target:'warden'}));
  // The run pauses at the Reaction with nobody answering it yet.
  const execute=h.api.state.bridge.execute_action_sequence;
  await execute({});const paused=h.saved();assert.equal(paused.status,'paused');
  await h.api.editQueuedActions(steps=>steps);
  assert.equal(h.saved().status,'ready');
  assert.equal(h.saved().steps[1].selection.map_revision,2);
  assert.equal(h.saved().steps[0].selection.map_revision,1,'the committed move is sent as it was saved');
});
test('a queue paused for the GM, already answered, carries on from Execute',async()=>{
  const h=harness(),world=reacting(h);h.win.onRespond=null;
  await h.api.appendQueuedAction(mapped('move',{actor:'hero',destination:[25,25,0]}));
  await h.api.appendQueuedAction(mapped('attack',{actor:'hero',target:'warden'}));
  await h.api.state.bridge.execute_action_sequence({});
  h.api.state.actionSequence=h.saved();
  const markup=h.api.sequenceMarkup();
  assert.match(markup,/data-sequence-run/,'Execute is lit');
  assert.match(markup,/Paused for a rules decision the GM settles, such as a Reaction to your move\. Press Execute to carry on\./);
  assert.doesNotMatch(markup,/Resolve Movement Reaction decision/);
  world.reaction=false;// the GM settled it in the answer already given
  await h.api.flushQueuedActions();
  assert.deepEqual(h.saved().steps.map(step=>step.status),['committed','committed']);
  assert.equal(h.saved().status,'completed');
});
test('a step the map can no longer place after the Reaction is set aside in one sentence; End turn still ends the turn',async()=>{
  const h=harness(),world=reacting(h,{lost:step=>step.source.action_id==='attack'&&world.map>1});
  await h.api.appendQueuedAction(mapped('move',{actor:'hero',destination:[25,25,0]}));
  await h.api.appendQueuedAction(mapped('attack',{actor:'hero',target:'warden'}));
  await h.api.appendQueuedAction(h.action('end-turn'),{flush:true});
  assert.deepEqual(h.saved().steps.map(step=>[step.source.action_id,step.status]),[['move','committed'],['end-turn','committed']]);
  assert.equal(h.api.state.queueDropNote.text,
    'Not done: attack. The fight changed while the GM resolved the reaction, so choose it again. Your turn still ends.');
  assert.equal(h.responses.length,2,'the GM answers the move, then the ended turn');
});
test('a GM answer that leaves the Reaction unsettled keeps the rest of the queue waiting, with Execute on',async()=>{
  const h=harness(),world=reacting(h);h.win.onRespond=null;
  await h.api.appendQueuedAction(mapped('move',{actor:'hero',destination:[25,25,0]}));
  await h.api.appendQueuedAction(mapped('attack',{actor:'hero',target:'warden'}));
  await h.api.appendQueuedAction(h.action('end-turn'),{flush:true});
  assert.equal(world.reaction,true,'the GM answered without settling it');
  assert.deepEqual(h.saved().steps.map(step=>[step.source.action_id,step.status]),
    [['move','committed'],['attack','pending'],['end-turn','pending']],'nothing is dropped');
  assert.equal(h.saved().status,'ready');
  h.api.state.actionSequence=h.saved();
  const markup=h.api.sequenceMarkup();
  assert.match(markup,/data-sequence-run/,'Execute is lit');
  assert.match(markup,/The GM hasn’t settled the rules decision yet, such as a Reaction to your move, so the rest of the queue waits\. Ask the GM about it in the message box, then press Execute\./);
  assert.doesNotMatch(markup,/Not done/);
  // Pressing Execute again before the GM settles it changes nothing.
  await h.api.flushQueuedActions();
  assert.deepEqual(h.saved().steps.map(step=>step.status),['committed','pending','pending']);
  assert.ok(h.api.state.queueDropNote?.gmHold);
  // The player asks in the message box and the GM settles it, finishing the move; Execute then runs
  // the rest, read against the map as it is now.
  world.reaction=false;world.map++;
  await h.api.flushQueuedActions();
  assert.deepEqual(h.saved().steps.map(step=>step.status),['committed','committed','committed']);
  assert.equal(h.api.state.queueDropNote,null,'the waiting sentence goes once the queue runs');
});
test('after the Reaction is settled, a step refused for its own reason leaves the queue and End turn still ends the turn',async()=>{
  const h=harness(),world=reacting(h,{refuse:step=>step.source.action_id==='attack'?'The target is beyond the weapon’s reach.':''});
  await h.api.appendQueuedAction(mapped('move',{actor:'hero',destination:[25,25,0]}));
  await h.api.appendQueuedAction(mapped('attack',{actor:'hero',target:'warden'}));
  await h.api.appendQueuedAction(h.action('end-turn'),{flush:true});
  assert.equal(world.reaction,false);
  assert.ok(!h.api.state.queueDropNote?.gmHold,'not held for the GM');
  assert.match(h.api.state.queueDropNote.text,/^Not done: attack\. The target is beyond the weapon’s reach\. Your turn still ends\.$/);
  assert.equal(h.saved().steps.at(-1).source.action_id,'end-turn');
  assert.equal(h.saved().steps.at(-1).status,'committed');
});
test('a lone move paused for the GM shows no decision for the player once nothing is left to run',async()=>{
  const h=harness();reacting(h);h.win.onRespond=null;
  await h.api.appendQueuedAction(mapped('move',{actor:'hero',destination:[25,25,0]}),{flush:true});
  assert.equal(h.saved().status,'paused');
  h.api.state.actionSequence=h.saved();
  const markup=h.api.sequenceMarkup();
  assert.doesNotMatch(markup,/rules decision|Resolve|Waiting for the GM/);
  assert.doesNotMatch(markup,/data-sequence-run/,'nothing to run');
  assert.equal(h.responses.length,1,'the GM was asked to settle it');
});
