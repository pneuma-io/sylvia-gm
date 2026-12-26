const {test}=require('node:test');
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path');
const { runFrontend } = require('./frontend_sources.cjs');
const root=process.env.SYLVIA_SOURCE_ROOT || path.join(__dirname,'..');
const fixture=JSON.parse(fs.readFileSync(path.join(root,'tests/fixtures/td-delivered-character-selection.json')));
function setup(actor){
 const context={window:{},document:{addEventListener(){}}};
 runFrontend(context,{expose:{panelQA:['state','renderCharacterPanel','renderInventoryPanel','synchronizePanelActor','rulesetCardMarkup']}});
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
