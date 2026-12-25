const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs');const path=require('node:path');const {chromium}=require('playwright');
const { APP_PARTS, frontendFile } = require('./frontend_sources.cjs');
const frontend=path.resolve(__dirname,'../src-tauri/frontend');
test('card preview is escaped, explicit, guarded against duplicate clicks and refreshes general-source discovery',async()=>{
 const browser=await chromium.launch({headless:true,channel:process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),args:['--disable-gpu']});
 try {const page=await browser.newPage({viewport:{width:1280,height:900}});
 await page.route('https://sylvia-card.test/**',async route=>{
  const name=new URL(route.request().url()).pathname.slice(1)||'app.html';
  if(!['app.html',...APP_PARTS,'app.css','panel-workspace.js','shot-playback.js','panel-host.js','assets/sylvia-portrait.png'].includes(name))return route.abort();
  const body=frontendFile(name,{init:false,expose:{cardTest:['state','wireControls','renderCharacterProfiles']}});
  await route.fulfill({body,contentType:name.endsWith('.js')?'text/javascript':name.endsWith('.css')?'text/css':name.endsWith('.png')?'image/png':'text/html'});
 });
 await page.goto('https://sylvia-card.test/');
 await page.evaluate(()=>{
  const {state,wireControls,renderCharacterProfiles}=window.cardTest;wireControls();
  state.campaignCreationCatalog=[];renderCharacterProfiles();
  document.getElementById('connecting-overlay').style.display='none';
  document.getElementById('character-card-preview').hidden=false;
  window.cardCalls=[];state.bridge={preview_character_card_file:async()=>{cardCalls.push('preview');await new Promise(resolve=>setTimeout(resolve,30));return {status:'preview',source_sha256:'a'.repeat(64),name:'<img src=x onerror=alert(1)>',conversion_preview:{imported:['description','character_book: text'],transformed:[],preserved_only:['system_prompt'],unsupported:['foreign execution'],omitted:[],missing:['Personality','Tags'],left_out:['Lorebook entry "<b>Bell</b>" (not text)'],warnings:['This file holds something that looks like a key or password.']}}},confirm_character_card_import:async sha=>{cardCalls.push(sha);return {status:'imported',profile:{id:'source',name:'Vela'}}},campaign_creation_catalog:async()=>[{kind:'character_profile',id:'source',name:'Vela',summary:'A saved universal source.'}]};
  document.getElementById('settings-overlay').style.display='flex';
  document.querySelectorAll('[data-settings-tab]').forEach(el=>el.hidden=false);
  document.getElementById('import-character-card-btn').closest('[hidden]')?.removeAttribute('hidden');
 });
 await page.locator('#import-character-card-btn').evaluate(el=>{el.click();el.click()});
 await page.waitForFunction(()=>window.cardCalls.length===1&&window.cardTest.state.pendingCharacterCard);
 assert.match(await page.locator('#character-card-preview-title').innerText(),/Universal character card/);
 assert.equal(await page.locator('#character-card-preview-status').innerText(),'Needs ruleset adaptations');
 assert.match(await page.locator('#character-card-preview-next').innerText(),/Its lorebook comes too: New Campaign offers it with your party\.$/);
 assert.equal(await page.locator('#character-card-preview-details').getAttribute('open'),null);
 assert.match(await page.locator('#character-card-preview-notices').innerText(),/foreign execution/);
 assert.equal(await page.locator('#character-card-preview-warnings').innerText(),'This file holds something that looks like a key or password.');
 assert.equal(await page.locator('#character-card-preview-missing').innerText(),'Not in this file: Personality; Tags.');
 assert.equal(await page.locator('#character-card-preview-left-out').innerText(),'Left out: Lorebook entry "<b>Bell</b>" (not text).');
 await page.locator('#character-card-preview-details > summary').focus();
 await page.keyboard.press('Enter');
 assert.match(await page.locator('#character-card-preview-detail-text').innerText(),/preserved only: system_prompt/);
 assert.equal(await page.locator('#character-card-preview img').count(),0);
 for(const width of [1280,962,390]){
  await page.setViewportSize({width,height:900});
  await page.locator('#character-card-preview-details > summary').focus();
  await page.keyboard.press('Enter');
  assert.equal(await page.locator('#character-card-preview-details').getAttribute('open'),null);
  assert.equal(await page.locator('#character-card-preview-detail-text').isVisible(),false);
  const size=await page.locator('#character-card-preview').evaluate(el=>({scroll:el.scrollWidth,client:el.clientWidth}));
  assert(size.scroll<=size.client+1,`Preview overflow at ${width}`);
  await page.keyboard.press('Enter');
  assert.match(await page.locator('#character-card-preview-detail-text').innerText(),/preserved only: system_prompt/);
 }
 const output=process.env.SYLVIA_QA_SCREENSHOTS;if(output){fs.mkdirSync(output,{recursive:true});await page.locator('#character-card-preview').screenshot({path:path.join(output,'card-import-preview.png')});}
 await page.setViewportSize({width:390,height:400});
 await page.locator('#confirm-character-card-btn').evaluate(el=>{el.scrollIntoView();el.click();});
 await page.waitForFunction(()=>window.cardCalls.length===2&&!window.cardTest.state.pendingCharacterCard);
 assert.equal(await page.evaluate(()=>window.cardCalls[1]),'a'.repeat(64));
 assert.match(await page.locator('#character-card-outcome').innerText(),/Saved Vela as a Universal character card/);
 // The outcome is in view, however far down the preview's buttons were.
 assert(await page.locator('#character-card-outcome').evaluate(el=>{const box=el.getBoundingClientRect();return el.contains(document.elementFromPoint(box.x+5,box.y+5));}));
 assert.deepEqual(await page.evaluate(()=>window.cardTest.state.campaignCreationCatalog),[{kind:'character_profile',id:'source',name:'Vela',summary:'A saved universal source.'}]);
 // The import happened while the interview picker already existed. Its real options
 // must refresh, rather than merely enabling a stale placeholder-only select.
 assert.deepEqual(await page.locator('#character-profile-select option').evaluateAll(options=>options.map(option=>option.value)),['','source']);
 assert.match(await page.locator('#character-profile-select option[value=source]').innerText(),/Vela/);
 }finally{await browser.close();}
});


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

test("the character's note is shown apart, and is sent as the player leaves it",async()=>{
 const browser=await chromium.launch({headless:true,channel:process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),args:['--disable-gpu']});
 try{
  const page=await browser.newPage({viewport:{width:1280,height:900}});
  await page.route('https://sylvia-note.test/**',async route=>{
   const name=new URL(route.request().url()).pathname.slice(1)||'app.html';
   if(!['app.html',...APP_PARTS,'app.css','panel-workspace.js','shot-playback.js','panel-host.js','assets/sylvia-portrait.png'].includes(name))return route.abort();
   const body=frontendFile(name,{init:false,expose:{noteTest:['state','wireControls','openSettings']}});
   await route.fulfill({body,contentType:name.endsWith('.js')?'text/javascript':name.endsWith('.css')?'text/css':name.endsWith('.png')?'image/png':'text/html'});
  });
  await page.goto('https://sylvia-note.test/');
  await page.evaluate(()=>{
   const {state,wireControls,openSettings}=window.noteTest;wireControls();
   document.getElementById('connecting-overlay').style.display='none';
   window.sent=[];window.note='<b>Never</b> swims.';
   state.bridge={
    preview_character_card_file:async()=>({status:'preview',source_sha256:'a'.repeat(64),name:'Tamsin',summary:'Keeps the ferry.',conversion_preview:{},...(window.note===null?{}:{character_note:window.note})}),
    confirm_character_card_import:async(...chosen)=>{window.sent.push(chosen);return {status:'imported',profile:{id:'tamsin',name:'Tamsin'}}},
    campaign_creation_catalog:async()=>[],
   };
   openSettings('packages');
  });
  const text=page.locator('#character-card-preview-note-text');
  const bringIn=async(change)=>{
   await page.locator('#import-character-card-btn').click();
   await page.locator('#character-card-preview').waitFor();
   if(change)await change();
   await page.locator('#confirm-character-card-btn').click();
   await page.locator('#character-card-preview').waitFor({state:'hidden'});
  };
  await bringIn(async()=>{
   assert.equal(await text.inputValue(),'<b>Never</b> swims.');
   assert.equal(await page.locator('#character-card-preview-text').innerText(),'Keeps the ferry.');
   for(const width of [1280,390]){
    await page.setViewportSize({width,height:900});
    const size=await page.locator('#character-card-preview').evaluate(el=>[el.scrollWidth,el.clientWidth]);
    assert(size[0]<=size[1]+1,`the preview overflows at ${width}`);
   }
  });
  await bringIn(()=>text.fill('Fears deep water.'));
  await bringIn(()=>text.fill(''));
  await page.evaluate(()=>{window.note=null;});
  await bringIn(async()=>assert.equal(await text.isVisible(),false));
  assert.deepEqual(await page.evaluate(()=>window.sent.map(chosen=>chosen[2]??null)),['<b>Never</b> swims.','Fears deep water.','',null]);
 }finally{await browser.close();}
});
