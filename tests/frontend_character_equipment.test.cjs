const {test}=require('node:test');
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path');
const { runFrontend } = require('./frontend_sources.cjs');
const root=process.env.SYLVIA_SOURCE_ROOT || path.join(__dirname,'..');
const fixture=JSON.parse(fs.readFileSync(path.join(root,'tests/fixtures/td-delivered-character-selection.json')));
function setup(actor){
 const context={window:{},document:{addEventListener(){}}};
 runFrontend(context,{expose:{panelQA:['state','renderCharacterPanel','renderInventoryPanel','synchronizePanelActor','rulesetCardMarkup','renderPreparedEquipment','panelActionCheckKey']}});
 const api=context.window.panelQA,character=JSON.parse(JSON.stringify(fixture.character));
 const loadout={id:'operations.loadout',renderer:'inventory',data:character.data,actions:[]};
 api.state.panelProjection={player_control:fixture.player_control,surfaces:[fixture.map,character,loadout]};
 api.state.tacticalSelections[fixture.map.id]={actor};
 return {api,character,loadout};
}
test('Selected Character exposes the admitted native equipment controls',()=>{
 const {api,character}=setup('vesper'),html=api.renderCharacterPanel(character);
 for(const id of ['cycle','reload-retain','recover-recoil'])assert.match(html,new RegExp('data-panel-action-id="'+id+'"'));
 assert.match(html,/data-panel-actor-id="vesper"/);
});
test('Loadout uses the selected entity and the owning Character surface actions',()=>{
 const {api,loadout}=setup('vesper'),html=api.renderInventoryPanel(loadout.data,loadout);
 assert.match(html,/<strong>Vesper<\/strong>/);assert.doesNotMatch(html,/<strong>Hex<\/strong>/);
 assert.match(html,/data-panel-id="operations.character"/);assert.match(html,/data-panel-action-id="reload-retain"/);
 api.synchronizePanelActor('autodrone_alpha');assert.equal(api.state.characterInspection.id,'autodrone_alpha');
 assert.match(api.renderInventoryPanel(loadout.data,loadout),/<strong>Autodrone Alpha<\/strong>/);
});
// Inventory chips made from item ids read as names: a single-word id gets its capital, as multi-word ids already
// do. Proper names (apostrophes) need the Ruleset package to declare them; that part of issue 128 stays open.
test('Inventory chips give single-word item ids a capital, like multi-word ids',()=>{
 const {api,loadout}=setup('vesper');
 loadout.data.entities.vesper.inventory=['greatsword','flail','dungeoneers_pack','chain_mail','gp',
  {item_id:'javelin',quantity:4},{name:'Named by the owner'},'Already Named'];
 const chips=[...api.renderInventoryPanel(loadout.data,loadout).matchAll(/<span class="panel-inventory-item"[^>]*>([^<]*)<\/span>/g)].map(match=>match[1]);
 assert.deepEqual(chips,['Greatsword','Flail','Dungeoneers Pack','Chain Mail','Gp','Javelin \u00d7 4','Named by the owner','Already Named']);
});
// A chip says what its item is doing, for a panel look to draw: held in the active set's hands, worn, one of the
// equipment policy's weapons, or an amount whose declared name says where its count goes, such as a purse.
test('Inventory chips mark held, worn, weapon and counted items',()=>{
 const {api,loadout}=setup('vesper');
 Object.assign(loadout.data.entities.vesper,{inventory:['greatsword','flail','chain_mail','shield','rope','shell','10_minutes_of_rope'],inventory_quantities:{shell:18},
  weapon_sets:{active_set:'melee',melee:{main_hand:'greatsword',off_hand:null},ranged:{main_hand:'flail',off_hand:null}},
  worn_armor:{inventory_item:'chain_mail'},worn_shield:{inventory_item:'shield'}});
 loadout.data.item_names={shell:'{count} shells'};
 loadout.data.equipment={sets:[],weapons:[{id:'greatsword'},{id:'flail'}]};
 const chips=Object.fromEntries([...api.renderInventoryPanel(loadout.data,loadout).matchAll(/<span class="panel-inventory-item"([^>]*)>([^<]*)<\/span>/g)]
  .map(match=>[match[2],match[1].trim()]));
 assert.deepEqual(chips,{'Greatsword':'data-inventory-held="hand" data-inventory-kind="weapon"','Flail':'data-inventory-kind="weapon"',
  'Chain Mail':'data-inventory-held="worn"','Shield':'data-inventory-held="worn"','Rope':'','18 shells':'data-inventory-counted=""','10 Minutes Of Rope':''});
});
// A weapon held in both hands is saved in each. It's one weapon when both hands hold the same copy, or, with no
// copies recorded, when it takes or allows both hands or only one is carried.
test('The Character panel names a weapon held in both hands once, and two weapons twice',()=>{
 const policy={sets:[],weapons:[{id:'long_pole',hands:2},{id:'staff',hands:1,versatile:true},{id:'short_knife',hands:1},{id:'club',hands:1}]};
 const held=(main,off,{refs,carried={}}={})=>{
  const {api,character,loadout}=setup('vesper');
  loadout.data.equipment=policy;
  const entity=character.data.entities.vesper;
  Object.assign(entity,{inventory:[main,off],inventory_quantities:carried,weapon_sets:{active_set:'melee',melee:{main_hand:main,off_hand:off}}});
  if(refs)entity.weapon_copy_refs={melee:refs};
  return /<div class="weapon-set-line"><span>Melee<\/span> ([^<]*)</i.exec(api.renderCharacterPanel(character))[1];
 };
 const cases=[
  ['takes both hands','long_pole','long_pole',{carried:{long_pole:2}},1],
  ['may take both hands','staff','staff',{carried:{staff:2}},1],
  ['the same copy in each hand','short_knife','short_knife',{refs:{main_hand:2,off_hand:2},carried:{short_knife:3}},1],
  ['two copies','short_knife','short_knife',{refs:{main_hand:1,off_hand:2},carried:{short_knife:2}},2],
  ['two copies nobody numbered','short_knife','short_knife',{carried:{short_knife:2}},2],
  ['two copies of a weapon that may take both hands','staff','staff',{refs:{main_hand:1,off_hand:2},carried:{staff:2}},2],
  ['only one carried','unknown_blade','unknown_blade',{carried:{unknown_blade:1}},1],
  ['two different weapons','short_knife','club',{},2],
 ];
 for(const [why,main,off,more,named] of cases)assert.equal(held(main,off,more).split(' / ').length,named,why);
});
test('Legacy Stance receipt displays Character without rewriting the native receipt',()=>{
 const {api}=setup('hex'),card={version:1,title:'Stance',summary:[{label:'Actor',value:'Hex',emphasis:false}],details:[],actions:[]};
 assert.match(api.rulesetCardMarkup(card,''),/>Character<\/span>/);assert.equal(card.summary[0].label,'Actor');
});
// The price comes from the rules' check of this exact change and the words from the policy. A name or a note is
// shown as text, whatever it holds.
test('An equipment button says when its change is past the free ones',()=>{
 const {api,loadout}=setup('vesper');
 const note='Again costs <b>the Action</b>.',use=set=>({id:'use-'+set,intent:'use_set',available:true,checks_required:true,params:{set_name:set},bindings:{actor_state:'actor'}});
 loadout.data.equipment={weapons:[{id:'long_pole',hands:2,sets:['melee']},{id:'sling',hands:1,sets:['ranged']}],
  sets:[{id:'melee',label:'Melee',switch_action:'use-melee'},{id:'ranged',label:'Ranged',switch_action:'use-ranged'}],
  changes_resource:'weapon_change',paid_change_note:note};
 loadout.actions=[use('melee'),use('ranged')];
 const entity=Object.assign(loadout.data.entities.vesper,{inventory:['long_pole','sling'],
  weapon_sets:{active_set:'melee',melee:{main_hand:'long_pole',off_hand:'long_pole'},ranged:{main_hand:'sling',off_hand:null}}});
 const price=(resource,amount=1)=>({resource,label:resource,amount});
 const says=check=>{
  api.state.panelActionChecks=new Map(check?[[api.panelActionCheckKey(loadout,loadout.actions[1],'vesper'),check]]:[]);
  const html=api.renderPreparedEquipment({id:'vesper',data:{name:'Vesper'}},entity,loadout);
  return /data-panel-action-id="use-ranged"[^]*?data-paid-change>([^]*?)<\/small>/.exec(html)[1];
 };
 // Every price the change could be paid with, and what paying it now takes.
 const costs=(alternatives,takes=alternatives.slice(0,1))=>({available:true,cost:{text:'',spends:[{alternatives,takes}]}});
 const either=[price('weapon_change'),price('action')],shown='Again costs &lt;b&gt;the Action&lt;/b&gt;.';
 for(const [why,check] of [['paid by the first of two',costs([price('surge'),price('action')])],['the free change is spent',costs(either,[price('action')])],
  ['the free change comes back for the Action',costs([price('weapon_change')],[price('action'),price('weapon_change')])],
  ['one entry is free and another is not',{available:true,cost:{text:'',spends:[{alternatives:either,takes:either.slice(0,1)},{alternatives:[price('bonus')],takes:[price('bonus')]}]}}]])
  assert.equal(says(check),shown,why);
 for(const [why,check] of [['not checked yet',null],['still checking',{available:false,pending:true}],['refused',{...costs([price('action')]),available:false}],
  ['free change',costs([price('weapon_change',2)])],['free change, or else the Action',costs(either)],['nothing is taken outside a fight',costs([price('action')],[])],['no change to pay for',{available:true,cost:null}]])assert.equal(says(check),'',why);
 delete loadout.data.equipment.paid_change_note;
 assert.equal(says(costs([price('action')])),'','a Ruleset without the words');
});
