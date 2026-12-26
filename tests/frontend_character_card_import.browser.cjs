const {test}=require('node:test');
const assert=require('node:assert/strict');
const {chromium}=require('playwright');
const { APP_PARTS, frontendFile } = require('./frontend_sources.cjs');
test('campaign picker and rendered Ready summary use the package-friendly Lite name with exact saved bindings',async()=>{
 const browser=await chromium.launch({headless:true,channel:process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),args:['--disable-gpu']});
 try {
  const page=await browser.newPage({viewport:{width:1280,height:900}});
  await page.route('https://sylvia-setup-name.test/**',async route=>{
   const name=new URL(route.request().url()).pathname.slice(1)||'app.html';
   if(!['app.html',...APP_PARTS,'app.css','panel-workspace.js','shot-playback.js','panel-host.js','campaign-plan-browser.js','assets/sylvia-portrait.png'].includes(name))return route.abort();
   const body=frontendFile(name,{init:false,expose:{setupNameTest:['state','showConstructionPanel','showConstructionStep','constructionReviewText']}});
   await route.fulfill({body,contentType:name.endsWith('.js')?'text/javascript':name.endsWith('.css')?'text/css':name.endsWith('.png')?'image/png':'text/html'});
  });
  await page.goto('https://sylvia-setup-name.test/');
  const result=await page.evaluate(async()=>{
   const {state,showConstructionPanel,showConstructionStep}=window.setupNameTest;
   document.getElementById('connecting-overlay').style.display='none';
   document.getElementById('session-frame').style.display='flex';
   Object.assign(state,{activeCampaignId:'synthetic',activeSessionId:'interview',activeSessionRole:'builder',view:'session'});
   const ruleset={id:'sylvia.srd-lite.bg3',version:'0.3.11',content_sha256:'a'.repeat(64)};
   const setting={id:'test.setting',version:'1',content_sha256:'b'.repeat(64)};
   const catalog=[
    {kind:'ruleset',...ruleset,selection_id:ruleset.id,title:'D&D 5e SRD 5.2.1',compatible_settings:[{...setting,ruleset}]},
    {kind:'ruleset',id:'test.other',version:'9',content_sha256:'d'.repeat(64),selection_id:'test.other',title:'Another authored ruleset',compatible_settings:[]},
    {kind:'campaign_setting',...setting,title:'Synthetic Setting'},
    {kind:'campaign_plan',id:'test-plan',version:'1',content_sha256:'c'.repeat(64),title:'Synthetic Plan',ruleset,campaign_setting:setting},
   ];
   const before=JSON.stringify(catalog);
   state.bridge={campaign_creation_catalog:async()=>catalog,campaign_party_options:async()=>({player_archetypes:[],companions:[]})};
   await showConstructionPanel('test-plan');
   document.getElementById('construction-name').value='Synthetic setup';
   showConstructionStep(7);
   return {selected:document.getElementById('construction-package').value,labels:Array.from(document.getElementById('construction-package').options,option=>[option.value,option.textContent]),before,after:JSON.stringify(catalog)};
  });
  assert.equal(result.selected,'sylvia.srd-lite.bg3');
  assert.deepEqual(result.labels,[['','No Ruleset — narrative play'],['sylvia.srd-lite.bg3','SRD Lite'],['test.other','Another authored ruleset']]);
  assert.equal(result.after,result.before,'Display naming must not rewrite package IDs, versions, hashes or bindings');
  assert.match(await page.locator('#construction-review').innerText(),/Ruleset: SRD Lite/);
  assert.doesNotMatch(await page.locator('#construction-review').innerText(),/D&D 5e SRD/);
 }finally{await browser.close();}
});
