const {test}=require('node:test');
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path');
const { runFrontend } = require('./frontend_sources.cjs');
const root=process.env.SYLVIA_SOURCE_ROOT || path.join(__dirname,'..');
const fixture=JSON.parse(fs.readFileSync(path.join(root,'tests/fixtures/td-delivered-character-selection.json')));
function setup(actor){
 const context={window:{},document:{addEventListener(){}}};
 runFrontend(context,{expose:{panelQA:['state','renderCharacterPanel','renderInventoryPanel','synchronizePanelActor','rulesetCardMarkup','itemSpellings','queueAsked','renderPreparedEquipment','panelActionCheckKey']}});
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
// The pack counts a weapon's ammunition, so each kind has to read as a name. SRD Lite declares names for the arrow and
// the dart; the page makes the other four from their ids. Rename one, or add one, and write here what a player reads.
test('Every kind of SRD Lite ammunition reads as a name in the pack',()=>{
 const ruleset=path.join(root,'rulesets/srd-lite');
 const [,list]=/^  srd_ammunition: \[([^\]]+)\]$/m.exec(fs.readFileSync(path.join(ruleset,'runtime/ruleset.yaml'),'utf8').replaceAll('\r\n','\n'));
 const record=JSON.parse(fs.readFileSync(path.join(ruleset,'package-record.json'),'utf8'));
 const {api,loadout}=setup('vesper');
 loadout.data.item_names=record.ui_surfaces.find(surface=>surface.renderer==='inventory').source.fields.item_names.value;
 loadout.data.entities.vesper.inventory=list.split(', ').map(item_id=>({item_id,quantity:7}));
 const chips=[...api.renderInventoryPanel(loadout.data,loadout).matchAll(/<span class="panel-inventory-item"[^>]*>([^<]*)<\/span>/g)].map(match=>match[1]);
 assert.deepEqual(chips.sort(),['Arrow','Bolt','Bullet','Dart','Needle','Sling Bullet'].map(name=>name+' \u00d7 7'));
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
// The owner turns "Use this set" off for a set with no main-hand weapon. The card says why under the button, not
// only in its tooltip; while the owner's answer is on its way, and for a set that can be used, it adds no line.
test("An empty set says beside its button why it can't be used",()=>{
 const reason='This set has no main-hand weapon. Choose one and press Equip first.';
 const drawn=(main_hand,answer,revision=4)=>{
  const {api,loadout}=setup('vesper');
  Object.assign(loadout.data.entities.vesper,{inventory:['longbow'],weapon_sets:{active_set:'melee',melee:{main_hand:'mace',off_hand:null},ranged:{main_hand,off_hand:null}}});
  loadout.data.equipment={sets:[{id:'ranged',label:'Ranged',prepare_action:'prepare-ranged',switch_action:'activate-ranged'}],
   weapons:[{id:'longbow',label:'Longbow',hands:2,sets:['ranged']}]};
  loadout.actions=[{id:'prepare-ranged',label:'Equip ranged',intent:'prepare',bindings:{actor_state:'actor',loadout:'declared_action'},params:{}},
   {id:'activate-ranged',label:'Use this set',intent:'switch',bindings:{actor_state:'actor'},params:{set_name:'ranged'},available:true}];
  const option=action=>({surface:loadout.id,action,granted:true,asks_gm:false,cost_declared:false,available:true,...(action==='activate-ranged'?answer:{})});
  Object.assign(api.state.panelProjection,{campaign_id:'c',revision:4});
  Object.assign(api.state,{activeCampaignId:'c',activeSessionId:'gm',activeSessionRole:'dm'});
  api.state.panelOptions={campaign_id:'c',revision,closed:null,queue_asked:api.queueAsked(),queue_counted:true,shared:[],
   characters:[{id:'vesper',turn:[],options:loadout.actions.map(action=>option(action.id))}]};
  const html=api.renderInventoryPanel(loadout.data,loadout);
  const button=/<button[^>]*data-panel-action-id="activate-ranged"[^>]*>[^<]*<small class="equipment-paid-change"[^>]*><\/small><\/button>(?:<small class="equipment-why">([^<]*)<\/small>)?/.exec(html);
  assert.ok(button,'the button is drawn');
  return {off:/\sdisabled/.test(button[0]),why:button[1]};
 };
 assert.deepEqual(drawn(null,{available:false,reason}),{off:true,why:reason});
 assert.equal(drawn(null,{available:false,reason},3).why,undefined);
 assert.equal(drawn(null,{}).why,undefined);
 assert.equal(drawn('longbow',{available:false,reason:'Change weapon sets on this turn.'}).why,undefined);
});
// A magic weapon is one copy of its base weapon, named in the creature's saved `magic_items`.
function armed(entity,weapons){
 const {api,loadout}=setup('vesper');
 Object.assign(loadout.data.entities.vesper,entity);
 loadout.data.equipment={weapon_marks:['+1','+2','+3'],sets:[{id:'melee',label:'Melee',prepare_action:'prepare-melee',switch_action:'activate-melee'}],
  weapons:weapons||[{id:'longsword',label:'Longsword',words:'long sword',hands:1,versatile:true,sets:['melee']},{id:'greatsword',label:'Greatsword',hands:2,sets:['melee']},
   {id:'longbow',label:'Longbow',hands:2,sets:['ranged']}]};
 loadout.actions=[{id:'prepare-melee',label:'Equip melee',intent:'prepare',bindings:{actor_state:'actor',loadout:'declared_action'},params:{}}];
 const html=api.renderInventoryPanel(loadout.data,loadout);
 const main=html.slice(html.indexOf('data-equipment-slot="main_hand"'),html.indexOf('data-equipment-slot="off_hand"')>0?html.indexOf('data-equipment-slot="off_hand"'):undefined);
 return {html,options:[...main.matchAll(/<option value="([^"]*)"[^>]*>([^<]*)<\/option>/g)].map(match=>[match[2],match[1].replaceAll('&quot;','"')]).slice(1),
  chips:[...html.matchAll(/<span class="panel-inventory-item"[^>]*>([^<]*)<\/span>/g)].map(match=>match[1]),
  inHand:[...html.matchAll(/<span class="panel-inventory-item" data-inventory-held="hand"[^>]*>([^<]*)<\/span>/g)].map(match=>match[1])};
}
test('A magic copy of a weapon is offered and listed by its own name, beside the plain ones',()=>{
 const {options,chips}=armed({inventory:['longsword','rope'],inventory_quantities:{longsword:3,rope:1},
  inventory_weapon_copies:{longsword:{minimum:1,maximum:3,removed:[]}},
  magic_items:[{item:'weapon_plus_1',name:'+1 Longsword',weapon:'longsword',copy:2,counted:''}]});
 assert.deepEqual(options,[['Longsword','["longsword",1]'],['+1 Longsword','["longsword",2]'],['Longsword (2nd)','["longsword",3]']]);
 assert.deepEqual(chips,['Longsword × 2','+1 Longsword','Rope']);
});
test('A pack that holds only the magic copy lists no plain one',()=>{
 const {options,chips}=armed({inventory:['longsword'],inventory_quantities:{longsword:1},
  magic_items:[{item:'weapon_plus_1',name:'+1 Longsword',weapon:'longsword',copy:1,counted:''}]});
 assert.deepEqual(options,[['+1 Longsword','["longsword",1]']]);assert.deepEqual(chips,['+1 Longsword']);
});
// Only the copy in hand says "In hand": the plain chip, the magic one, or both.
test('Of a plain and a magic copy, only the one in hand is marked',()=>{
 const inHand=(main_hand,off_hand,magic=[2])=>armed({inventory:['longsword'],inventory_quantities:{longsword:2},
  magic_items:magic.map(copy=>({item:'weapon_plus_1',name:'+1 Longsword',weapon:'longsword',copy,counted:''})),
  weapon_sets:{active_set:'melee',melee:{main_hand:'longsword',off_hand:off_hand&&'longsword'}},
  weapon_copy_refs:{melee:{main_hand,off_hand}}}).inHand;
 assert.deepEqual(inHand(1,null),['Longsword']);assert.deepEqual(inHand(2,null),['+1 Longsword']);
 assert.deepEqual(inHand(2,2),['+1 Longsword']);assert.deepEqual(inHand(1,2),['Longsword','+1 Longsword']);
 assert.deepEqual(inHand(1,null,[1,2]),['+1 Longsword × 2']);
});
// The page offers a name from an older save only if the Ruleset reads it, or Equip would be refused. The play
// `an_older_pack_equips_every_name_the_page_offers` puts the same names to the rules.
test('Equip offers exactly the spellings the Ruleset reads',()=>{
 const lines=fs.readFileSync(path.join(root,'rulesets/srd-lite/runtime/ruleset.yaml'),'utf8').split(/\r?\n/);
 const read=lines.slice(lines.indexOf('  srd_weapon_spellings:')+1);
 const spellings={};
 for(const line of read){
  const row=/^  - \{weapon: (\w+), name: '(.+)'\}$/.exec(line);
  if(!row)break;
  (spellings[row[1]]||=[]).push(row[2]);
 }
 const {api}=setup('vesper');
 const inventoryPanel=JSON.parse(fs.readFileSync(path.join(root,'rulesets/srd-lite/package-record.json'),'utf8'));
 const policies=[];
 (function find(value){
  if(!value||typeof value!=='object')return;
  if(value.weapon_marks)policies.push(value);
  Object.values(value).forEach(find);
 })(inventoryPanel);
 const {weapons}=policies[0];
 assert.deepEqual(weapons.map(weapon=>weapon.id).sort(),Object.keys(spellings).sort());
 for(const weapon of weapons)assert.deepEqual([...api.itemSpellings(weapon)].sort(),spellings[weapon.id].sort(),weapon.id);
 const names=JSON.parse(fs.readFileSync(path.join(root,'tests/fixtures/magic-weapon-names.json'),'utf8'));
 const everyWeapon=weapons.map(weapon=>({...weapon,sets:['melee']}));
 for(const {name,shown} of names.read)assert.deepEqual(armed({inventory:[name],inventory_quantities:{}},everyWeapon).options,[[shown,JSON.stringify([name,null])]],name);
 for(const name of names.ordinary)assert.deepEqual(armed({inventory:[name],inventory_quantities:{}},everyWeapon).options,[],name);
});
// A choice made and not yet equipped is dropped when the item leaves the pack or takes its new name.
test('A chosen weapon that has left the pack is no longer sent',()=>{
 const {api,loadout}=setup('vesper'),entity=loadout.data.entities.vesper;
 const draft=(inventory,chosen)=>{
  Object.assign(entity,{inventory,inventory_quantities:{},weapon_sets:{active_set:'melee',melee:{main_hand:'club',off_hand:null}}});
  loadout.data.equipment={weapon_marks:['+1','+2','+3'],sets:[{id:'melee',label:'Melee',prepare_action:'p',switch_action:'a'}],
   weapons:['club','spear','longsword'].map(id=>({id,label:id,hands:1,sets:['melee']}))};
  if(chosen)Object.assign([...api.state.equipmentDrafts.values()][0],chosen);
  api.renderInventoryPanel(loadout.data,loadout);
  return [...api.state.equipmentDrafts.values()][0].main_hand;
 };
 assert.equal(draft(['club','spear','+1 longsword']),'club');
 assert.equal(draft(['club','spear','+1 longsword'],{main_hand:'+1 longsword',main_copy:null}),'+1 longsword');
 assert.equal(draft(['club','spear','longsword']),'club');
 assert.equal(draft(['club','spear'],{main_hand:'spear',main_copy:1}),'spear');
 assert.equal(draft(['club']),'club');
 // What the set holds stays chosen, though the pack doesn't list it.
 assert.equal(draft(['spear']),'club');
});
test('A magic weapon an older save holds only as a name can be chosen, in either spelling',()=>{
 const {options}=armed({inventory:['+1 longsword','Greatsword +2','+1 shield','+1 longsword of fire','Longbow +1'],inventory_quantities:{},magic_items:undefined});
 assert.deepEqual(options,[['+1 Longsword','["+1 longsword",null]'],['+2 Greatsword','["Greatsword +2",null]']]);
});
test('A magic item name is shown as text',()=>{
 const {html}=armed({inventory:['longsword'],inventory_quantities:{longsword:1},
  magic_items:[{item:'x',name:'<img src=x onerror=1>',weapon:'longsword',copy:1,counted:''}]});
 assert.doesNotMatch(html,/<img/);assert.match(html,/&lt;img src=x/);
});
// The Shield button names the Shield it puts on or takes off: the best one carried, by any spelling of its plus.
test('A Shield with a plus can be worn from the pack, and is called by its name',()=>{
 const shield=(entity)=>{
  const {api,loadout}=setup('vesper');
  Object.assign(loadout.data.entities.vesper,{weapon_sets:{active_set:null},worn_shield:null,last_shield:null,...entity});
  loadout.data.equipment={sets:[],weapons:[],weapon_marks:['+1','+2','+3'],shield_inventory_item:'shield',shield_label:'Shield',
   shield_set:'melee',wear_shield_action:'wear',remove_shield_action:'remove'};
  loadout.actions=[{id:'wear',label:'Wear'},{id:'remove',label:'Remove'}];
  const row=/<div class="equipment-shield"><span>([^<]*)<\/span><button[^>]*data-panel-action-id="([^"]*)"/.exec(api.renderInventoryPanel(loadout.data,loadout));
  return row&&[row[1],row[2]];
 };
 assert.deepEqual(shield({inventory:['shield'],inventory_quantities:{shield:1}}),['Shield carried','wear']);
 assert.deepEqual(shield({inventory:['+1 shield'],inventory_quantities:{}}),['+1 Shield carried','wear']);
 assert.deepEqual(shield({inventory:['shield','+1 Shield','Shield +2'],inventory_quantities:{}}),['+2 Shield carried','wear']);
 assert.deepEqual(shield({inventory:['shield','+1 Shield'],inventory_quantities:{'+1 Shield':0,shield:1}}),['Shield carried','wear']);
 assert.deepEqual(shield({inventory:['+1 Shield'],worn_shield:{inventory_item:'+1 Shield',armor_type:'shield',magic_bonus:1}}),['+1 Shield equipped','remove']);
 const own={inventory_item:'Sentinel Shield',armor_type:'shield',magic_bonus:1};
 assert.deepEqual(shield({inventory:['Sentinel Shield'],worn_shield:own}),['Sentinel Shield equipped','remove']);
 assert.deepEqual(shield({inventory:['Sentinel Shield'],last_shield:own}),['Sentinel Shield carried','wear']);
 assert.deepEqual(shield({inventory:['Sentinel Shield','shield','+1 Shield'],last_shield:own}),['Sentinel Shield carried','wear']);
 assert.deepEqual(shield({inventory:['Sentinel Shield','+2 Shield'],last_shield:own}),['+2 Shield carried','wear']);
 assert.deepEqual(shield({inventory:['shield'],last_shield:own}),['Shield carried','wear']);
 assert.equal(shield({inventory:['Sentinel Shield']}),null);
 for(const name of ['+4 shield','+1 shield of the moon','Shieldwall +1','+1  shield'])assert.equal(shield({inventory:[name],inventory_quantities:{}}),null);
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
