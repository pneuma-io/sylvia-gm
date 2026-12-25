const test = require('node:test');
const assert = require('node:assert/strict');
const { runFrontend } = require('./frontend_sources.cjs');
function app() {
  const sandbox = { window: {}, document: { addEventListener() {} } };
  runFrontend(sandbox, { expose: { projectionQA: ['renderProjection'] } });
  return { ...sandbox.window.SylviaGMFrontend, ...sandbox.window.projectionQA };
}

const receipts = [
  ['check_character_profile_draft', {success:true,valid:true,published:false}, 'Character Profile checked', 'Draft is valid'],
  ['publish_character_profile', {success:true,published:true,name:'Vela',campaign_ready:false}, 'Character Profile saved', 'Vela'],
  ['open_character_profile', {success:true,published:false,path:'vela-copy.json'}, 'Character Profile draft opened', 'vela-copy.json'],
  ['check_participant_draft', {success:true,status:'valid_draft',published:false,complete_entity_state:{private:'SECRET'}}, 'Character draft checked', 'selected Ruleset'],
  ['check_participant_draft_file', {success:true,status:'valid_draft',published:false,complete_entity_state:{private:'SECRET'},draft_path:'PRIVATE DRAFT'}, 'Character draft checked', 'selected Ruleset'],
  ['publish_participant_artifact_file', {success:true,status:'published',kind:'player_character',title:'New hero',draft_version:'PRIVATE HASH'}, 'Player Character saved', 'New hero'],
  ['publish_participant_artifact', {success:true,status:'published',kind:'companion',title:'Vela'}, 'Companion saved', 'Vela'],
  ['publish_participant_artifact', {success:true,status:'published',kind:'player_character',title:'Hero'}, 'Player Character saved', 'Hero'],
  ['check_campaign_setting_draft', {success:true,status:'valid_draft'}, 'Setting draft checked', 'Draft is valid'],
  ['publish_campaign_setting', {success:true,title:'Relay world'}, 'Setting saved', 'Relay world'],
  ['preview_character_card_import', {success:true,published:false,profile_preview:{name:'Vela',foreign_configuration:'SECRET'},conversion_preview:{imported:['SECRET'],transformed:[],preserved_only:['SECRET'],unsupported:[],omitted:[]}}, 'Character Card preview', 'preserved only: 1'],
  ['import_character_card', {success:true,published:true,name:'Vela'}, 'Character Card imported', 'Adapt this source'],
  ['complete_creation_subflow', {success:true,status:'ready',summary:'Vela ready',boundary_conflicts:[]}, 'Creation ready for review', 'Review and select'],
  ['complete_creation_subflow', {success:false,status:'blocked',summary:'Review boundaries',boundary_conflicts:['Keep <original> history']}, 'Creation needs changes', 'Keep &lt;original&gt; history'],
];

for (const [tool_name,result,title,value] of receipts) test(`saved ${tool_name} ${result.status||title} survives reopen outside activity`,()=>{
  const api=app(), content={tool_name,result,activity:{attempt_id:'attempt',basis_message_id:'input'}};
  const before=JSON.stringify(content), card=api.toolResultMarkup(content,'');
  assert.match(card,/result-card-inline/);
  assert(card.includes(title),title); assert(card.includes(value),value);
  assert.doesNotMatch(card,/SECRET|Operation completed|tool-card|skill-check-/);
  assert.equal(api.toolResultMarkup(JSON.parse(before),''),card);
  const html=api.groupedAgentActivity([
    {message_id:'input',kind:'user',content:{text:'Check and save'}},
    {message_id:'receipt',kind:'evidence',content},
    {message_id:'terminal',kind:'evidence',content:{kind:'builder_attempt_terminal',attempt_id:'attempt',status:'completed'}}
  ],['USER',card,''],{},'builder').join('');
  assert(html.indexOf('</details>')<html.indexOf(title), 'result follows closed activity');
  assert.equal(JSON.stringify(content),before);
});

test('rejected Builder checks and publications never claim successful validation or save',()=>{
  const render=app().toolResultMarkup;
  for (const [tool_name] of receipts) {
    const html=render({tool_name,result:{success:false,status:'rejected',valid:true,published:true,name:'SECRET'}},'');
    assert.match(html,/inline-feedback/);
    assert.doesNotMatch(html,/SECRET|Profile saved|Character saved|Draft is valid|ready for review|Setting saved|Card imported/);
  }
});

test('malformed falsy declarations remain visible while absent and null routine cards stay quiet',()=>{
  const render=app().toolResultMarkup;
  for(const result_card of [false,0,'',[],{version:999}]) {
    assert.match(render({tool_name:'custom',result:{status:'committed',result_card}},''),/cannot be displayed/);
  }
  for(const result of [{status:'committed'},{status:'committed',result_card:null}])
    assert.equal(render({tool_name:'custom',result},''),'');
});

test('legacy saved bare-ability names and recorded facts survive without arithmetic',()=>{
  const render=app().toolResultMarkup;
  const content={tool_name:'d20_test',parameters:{ability:'constitution',target_number:12},result:{context:{_outcome:'failure',_adjusted_total:7,_d20_test:{results:[6],total:6,modifier:1},actor:{data:{name:'Vela'}}}}};
  const before=JSON.stringify(content),html=render(content,'');
  for(const value of ['Constitution check','Constitution','Vela','Failure','7','12'])assert(html.includes(value),value);
  assert.doesNotMatch(html,/D20 check|result-equation/);
  assert.equal(JSON.stringify(content),before);
});

test('malformed saved cards cannot be folded into routine activity or shared-write silence',()=>{
  const api=app();
  for(const result_card of [false,0,'']) {
    const content={tool_name:'custom',routine_activity:'character_update',status:'committed',action_id:'a',activity:{attempt_id:'attempt',basis_message_id:'input'},result:{status:'committed',result_card,activity_label:'Prepare creature'}};
    const card=api.toolResultMarkup(content,'');
    assert.match(api.renderProjection({kind:'tool_card',safe_payload:content}),/cannot be displayed/);
    const html=api.groupedAgentActivity([{message_id:'input',kind:'user',content:{}},{message_id:'receipt',kind:'evidence',content}],['USER',card],{},'dm').join('');
    assert.match(html,/cannot be displayed/);
  }
});

test('a refused character check leaves the chat once a later check of the same kind for the same draft passes', () => {
  const sandbox = { window: {}, document: { addEventListener() {} } };
  runFrontend(sandbox);
  const superseded = (contents) => [...sandbox.window.SylviaResultCards.supersededCheckFailures(contents)];
  // Saved checks carry the model's arguments as JSON text: the inline draft's participant, or the file.
  const inline = (name) => JSON.stringify({ summary: 's', participant: { name, level: 1 }, entity_state: '{}' });
  const file = (path) => JSON.stringify({ path, expected_version: 'a'.repeat(64) });
  const check = (tool_name, args, result) => ({ tool_name, arguments: args, result });
  const refused = (tool_name, args) => check(tool_name, args, { success: false, status: 'rejected' });
  const draftPassed = (args) => check('check_participant_draft', args, { success: true, status: 'valid_draft' });
  const neri = inline('Neri Vale');
  assert.deepEqual(superseded([refused('check_participant_draft', neri), null, draftPassed(neri)]), [0]);
  // The name is the character's, whatever its case or spacing.
  assert.deepEqual(superseded([refused('check_participant_draft', neri), draftPassed(inline(' neri vale '))]), [0]);
  // Another character's passing check leaves this one's refusal showing.
  assert.deepEqual(superseded([refused('check_participant_draft', neri), draftPassed(inline('Bram Alder'))]), []);
  // A file draft is named by its path, as the check or the later save gives it.
  const saved = check('publish_participant_artifact_file', file('characters\\neri.json'), {
    success: true,
    status: 'published',
  });
  assert.deepEqual(
    superseded([
      refused('check_participant_draft_file', file('./characters/neri.json')),
      refused('check_participant_draft_file', file('characters/bram.json')),
      saved,
    ]),
    [0],
  );
  // The usual order: check inline, fix, write the file, check the file. The owner names the file's
  // character in its result, so the file check answers the inline refusal.
  const fileCheck = (path, character_name, result) =>
    check('check_participant_draft_file', file(path), { ...result, draft_path: path, character_name });
  assert.deepEqual(
    superseded([
      refused('check_participant_draft', neri),
      fileCheck('drafts/neri.json', 'Neri Vale', { success: true, status: 'valid_draft' }),
    ]),
    [0],
  );
  // A name on both sides decides, whatever the files: another character's file passing leaves it.
  assert.deepEqual(
    superseded([
      fileCheck('drafts/neri.json', 'Neri Vale', { success: false, status: 'rejected' }),
      fileCheck('drafts/neri.json', 'Bram Alder', { success: true, status: 'valid_draft' }),
    ]),
    [],
  );
  // A refusal that names no draft stays: nothing shows the Builder fixed it.
  assert.deepEqual(superseded([refused('check_participant_draft', '{not json'), draftPassed(neri)]), []);
  assert.deepEqual(superseded([check('check_participant_draft', undefined, { success: false, status: 'rejected' }), draftPassed(neri)]), []);
  // A profile check is another kind: a passing draft check leaves its refusal showing.
  const profile = file('profiles/neri.md');
  assert.deepEqual(superseded([refused('check_character_profile_draft', profile), draftPassed(neri)]), []);
  assert.deepEqual(
    superseded([refused('publish_character_profile', profile), check('check_character_profile_draft', profile, { success: true, valid: true })]),
    [0],
  );
  // The newest refusal stays until something passes after it, and an error is not a refusal.
  assert.deepEqual(superseded([draftPassed(neri), refused('check_participant_draft', neri)]), []);
  assert.deepEqual(superseded([check('check_participant_draft', neri, { status: 'error' }), draftPassed(neri)]), []);
});

test('a refused character shows its Ruleset rule in plain words, and any other refusal one plain line', () => {
  const card = (result) => app().toolResultMarkup({ tool_name: 'check_participant_draft', result }, '');
  const rule = card({
    success: false,
    status: 'rejected',
    code: 'character_initial_state_rule_rejected',
    message: "This spell lineage must match the character's species.",
    validation_errors: [
      {
        code: 'character_initial_state_rule_rejected',
        phase: 'character_initial_state',
        message: "This spell lineage must match the character's species.",
        path: 'initial_state_validation',
        guidance: "Correct the indicated character choice or the Ruleset's validation declaration.",
      },
    ],
  });
  assert.match(rule, /This spell lineage must match the character(&#39;|')s species\./);
  assert.equal((rule.match(/spell lineage/g) || []).length, 1, 'the same reason shows once');
  assert.doesNotMatch(rule, /initial_state_validation|Correct the indicated|validation declaration/);
  // Refusals written for the Builder, the validator's own words, and schema issues with no sentence
  // read as one plain line: only a Ruleset rule's refusal is shown in its words.
  const validator = (code, message) => ({
    success: false,
    status: 'rejected',
    code,
    message,
    validation_errors: [{ code, phase: 'character_initial_state', message, path: 'participant' }],
  });
  for (const result of [
    validator('command_rejected', 'Initial character state is invalid'),
    validator('character_initial_state_schema_invalid', 'Initial character state does not match its Ruleset schema'),
    validator('command_rejected', 'This Ruleset has not declared complete character creation data'),
    validator('character_initial_state_validation_failed', "The Ruleset could not validate the character's declared choices."),
    { success: false, status: 'rejected', code: 'participant_artifact_invalid', message: 'Correct entity_state and retry.' },
    {
      success: false,
      status: 'rejected',
      code: 'participant_artifact_invalid',
      message: 'Correct participant against the selected Ruleset schema and retry.',
      validation_issues: [{ path: 'participant.level', kind: 'wrong_type', expected_type: 'integer' }],
    },
    { success: false, status: 'rejected', code: 'stale_file', message: 'Draft changed. Read and reconcile it.' },
  ]) {
    const line = card(result);
    assert.match(line, /Some of this character(&#39;|')s details don(&#39;|')t fit the rules yet/);
    assert.doesNotMatch(line, /Correct |participant\.level|Wrong Type|reconcile|Initial character state|declared/);
  }
});

test('a checked character draft says it is ready to save in plain words', () => {
  const card = app().toolResultMarkup(
    { tool_name: 'check_participant_draft', result: { success: true, status: 'valid_draft', published: false } },
    '',
  );
  assert(card.includes('Its starting numbers are worked out, and it is ready to save.'));
  assert.doesNotMatch(card, /computed starting values|publication/);
});
