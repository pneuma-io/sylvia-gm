const test=require('node:test'),assert=require('node:assert/strict');
const { runFrontend } = require('./frontend_sources.cjs');
test('reusable character target comes from saved binding and names the Setting by its title',()=>{
 const sandbox={window:{},document:{addEventListener(){}}};
 runFrontend(sandbox,{expose:{targetQA:['reusableCharacterTargetLabel','state']}});
 const {reusableCharacterTargetLabel:label,state}=sandbox.window.targetQA;
 const item={reusable:true,summary:'Vela — corrected Lite 0.3.4 / Last Cart Through',ruleset:{id:'sylvia.srd-lite.bg3',version:'0.3.6'},campaign_setting:{id:'pneuma.severed-lands',version:'1.0.0-alpha.2'}};
 const before=JSON.stringify(item);
 // No installed Setting to name it: the package ID stands in; a pre-release version isn't shown.
 assert.equal(label(item),'Saved Ruleset: SRD Lite 0.3.6 · Setting: pneuma.severed-lands');
 // The installed Setting's title, never its ID.
 state.campaignCreationCatalog=[{kind:'campaign_setting',id:'pneuma.severed-lands',version:'1.0.0-alpha.2',title:'The Severed Lands'}];
 assert.equal(label(item),'Saved Ruleset: SRD Lite 0.3.6 · Setting: The Severed Lands');
 // Another installed version of the same Setting still gives its title; a release version is shown.
 assert.equal(label({...item,campaign_setting:{id:'pneuma.severed-lands',version:'1.1.0'}}),
  'Saved Ruleset: SRD Lite 0.3.6 · Setting: The Severed Lands 1.1.0');
 assert.equal(item.ruleset.id,'sylvia.srd-lite.bg3');
 assert.equal(item.ruleset.version,'0.3.6');
 assert.equal(item.campaign_setting.id,'pneuma.severed-lands');
 assert.equal(JSON.stringify(item),before);
 assert.equal(label({...item,reusable:false}),'');assert.equal(label({reusable:true,summary:item.summary}),'');
 assert.equal(label({...item,ruleset:{id:'source-only'},campaign_setting:null}),'');
});
