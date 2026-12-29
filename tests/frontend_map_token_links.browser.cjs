const {test}=require('node:test');
const assert=require('node:assert/strict');
const path=require('node:path');
const {chromium}=require('playwright');
const { TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile, APP_PARTS } = require('./frontend_sources.cjs');

// A link between two tokens draws one line from centre to centre, under the tokens.
// SYLVIA_SHOT_DIR, when set, keeps a picture of each map for review.
for(const renderer of ['tactical_grid','coordinate_map']){
 test(`${renderer}: a link joins its two tokens`,{ timeout: TEST_TIMEOUT_MS },async()=>{
  const browser=await chromium.launch({headless:true,channel:process.platform==='win32'?'msedge':undefined,args:['--disable-gpu']});
  try{
   const page=await browser.newPage({viewport:{width:1200,height:860}});const errors=[];page.on('pageerror',e=>errors.push(e.message));
   await page.route('https://sylvia-links.test/**',async route=>{
    const name=new URL(route.request().url()).pathname.slice(1)||'app.html';
    if(!['app.html','app.css',...APP_PARTS,'panel-workspace.js','shot-playback.js','panel-host.js','campaign-plan-browser.js','assets/sylvia-portrait.png'].includes(name))return route.abort();
    const body=frontendFile(name,{init:false,expose:{linkTest:['state','renderRulesetPanelProjection']}});
    await route.fulfill({body,contentType:name.endsWith('.js')?'text/javascript':name.endsWith('.css')?'text/css':name.endsWith('.png')?'image/png':'text/html'});
   });
   await page.goto('https://sylvia-links.test/');
   await page.evaluate(renderer=>{
    document.getElementById('connecting-overlay').classList.add('hidden');const frame=document.getElementById('session-frame');frame.style.display='flex';frame.classList.add('left-sidebar-collapsed');frame.style.setProperty('--sidebar-width','760px');
    const api=window.linkTest;Object.assign(api.state,{activeCampaignId:'links',activeSessionId:'links-dm',activeSessionRole:'dm',view:'session',activeSnapshot:{revision:3}});
    const token=(id,label,x,y,links)=>({id,position:[x,y,0],height:6,facing:[1,0],footprint:{kind:'box',half_extents:[2,2]},active:true,display:{label,kind:'unit',...(links?{links}:{})}});
    const data={map_revision:1,map:{id:'yard',bounds:{min:[0,0,0],max:[50,40,20]},grid:{cell_size:5,unit:'ft',origin:[0,0]}},selection:{},
     entities:[token('wizard','Wizard',7.5,7.5,[{to:'goblin',kind:'hex',state:'steady'}]),token('goblin','Goblin',32.5,22.5),token('ogre','Ogre',37.5,7.5)],
     geometry:[],terrain:[],zones:[],objectives:[]};
    api.renderRulesetPanelProjection({campaign_id:'links',revision:3,shot_effects:[],surfaces:[{id:'map',title:'Combat map',renderer,minimum_size:96,default_size:520,actions:[],data}]});
   },renderer);
   const panel=page.locator('.ruleset-map-panel');await panel.scrollIntoViewIfNeeded();
   const lines=panel.locator('line.tactical-link');assert.equal(await lines.count(),1);
   const found=await panel.evaluate(node=>{
    const centre=id=>{const r=node.querySelector(`[data-tactical-entity="${id}"]`).getBoundingClientRect();return [r.left+r.width/2,r.top+r.height/2]};
    const line=node.querySelector('line.tactical-link').getBoundingClientRect();
    const wizard=centre('wizard');
    return {wizard,goblin:centre('goblin'),line:[line.left,line.top,line.right,line.bottom],
     top:document.elementFromPoint(...wizard)?.closest('[data-tactical-entity]')?.getAttribute('data-tactical-entity')};
   });
   const near=(a,b)=>Math.abs(a-b)<=2;
   assert.ok(near(found.line[0],found.wizard[0])&&near(found.line[1],found.wizard[1]),`The line starts off the wizard: ${JSON.stringify(found)}`);
   assert.ok(near(found.line[2],found.goblin[0])&&near(found.line[3],found.goblin[1]),`The line ends off the goblin: ${JSON.stringify(found)}`);
   assert.equal(found.top,'wizard','The token stays above its line and takes the click');
   assert.match(await panel.locator('[data-tactical-entity="wizard"]').getAttribute('aria-label'),/hex with Goblin \(steady\)/);
   if(process.env.SYLVIA_SHOT_DIR)await panel.locator('.tactical-scroll').screenshot({path:path.join(process.env.SYLVIA_SHOT_DIR,`token-link-${renderer}.png`)});
   assert.deepEqual(errors,[]);
  }finally{await browser.close()}
 });
}
