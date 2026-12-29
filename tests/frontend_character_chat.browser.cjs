const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs');const path=require('node:path');const {chromium}=require('playwright');
const { frontendFile } = require('./frontend_sources.cjs');
const frontend=path.resolve(__dirname,'../src-tauri/frontend');

// The real Home page and app.js, with a scripted owner bridge standing in for saved cards and a model.
async function openApp(browser,viewport){
 const page=await browser.newPage({viewport});
 const errors=[];page.on('pageerror',error=>errors.push(error.message));
 await page.route('https://sylvia-character-chat.test/**',async route=>{
  const name=new URL(route.request().url()).pathname.slice(1)||'app.html';
  const file=path.join(frontend,name);
  if(!file.startsWith(frontend)||!fs.existsSync(file))return route.abort();
  const body=frontendFile(name,{init:false,expose:{chatTest:['state','wireControls','showHome']}});
  await route.fulfill({body,contentType:name.endsWith('.js')?'text/javascript':name.endsWith('.css')?'text/css':name.endsWith('.png')?'image/png':'text/html'});
 });
 await page.goto('https://sylvia-character-chat.test/');
 await page.evaluate(()=>{
  const {state,wireControls,showHome}=window.chatTest;
  localStorage.setItem('sylvia-gm-home-tutorial-v1',JSON.stringify({status:'completed',step:0}));
  wireControls();
  document.getElementById('connecting-overlay').classList.add('hidden');
  document.getElementById('session-frame').style.display='flex';
  state.campaignIndexStatus='ready';
  showHome();
  state.modelChoices=[
   {provider_id:'synthetic',model_id:'model-a',provider_name:'Synthetic',model_name:'Model A'},
   {provider_id:'synthetic',model_id:'model-b',provider_name:'Synthetic',model_name:'Model B'},
  ];
  state.providerSettings={default_model:{provider_id:'synthetic',model_id:'model-b'}};
  const vela={artifact_id:'character-profile-'+'1'.repeat(24)+'-'+'a'.repeat(16),content_sha256:'a'.repeat(64),
   name:'Vela',summary:'A travelling archivist.',has_greeting:true};
  const hostile={artifact_id:'character-profile-'+'2'.repeat(24)+'-'+'b'.repeat(16),content_sha256:'b'.repeat(64),
   name:'<img src=x onerror="window.pwned=1">',summary:'<b>not bold</b>',has_greeting:false};
  const chats=new Map();const calls=[];window.calls=calls;window.failNext=false;
  // Like the owner: applied operations are remembered, removed cards stop chats, and
  // desktop errors arrive as 'code: message' text.
  const applied=new Set();window.chatStore=chats;window.cardsGone=new Set();window.loseReplyNext=false;
  const desktopError=(code,message)=>`${code}: ${message}`;
  const copy=value=>JSON.parse(JSON.stringify(value));
  const summary=chat=>({chat_id:chat.chat_id,character_name:chat.character.name,artifact_id:chat.character.artifact_id,
   message_count:chat.messages.length,updated_at:'2026-11-13T00:00:00+00:00',preview:chat.messages.at(-1)?.text||''});
  window.addReadOnlyChat=()=>{chats.set('character-chat-'+'9'.repeat(24),{chat_id:'character-chat-'+'9'.repeat(24),
   character:{...hostile},card_available:false,user_name:'You',provider_id:'synthetic',model_id:'model-a',
   messages:[{sequence:1,role:'user',text:'Are you there?'},{sequence:2,role:'character',text:'Still here.'}]});};
  state.bridge={
   character_chat:async command=>{
    calls.push(['character_chat',copy(command)]);
    // A held reply reports the retry wait the test sets; Stop ends it as the owner does.
    if(command.action==='reply_status')return {replying:Boolean(window.releaseReply),retrying:window.retrying||null,again_at:window.againAt};
    if(command.action==='stop_reply'){const stopped=Boolean(window.releaseReply);
     if(stopped){window.stopNext=true;window.releaseReply();}return {stopped};}
    if(command.action==='catalog')return {cards:[vela,hostile].filter(card=>!window.cardsGone.has(card.artifact_id)),
     chats:[...chats.values()].map(summary),unreadable_count:0};
    if(command.action==='open'){const chat=copy(chats.get(command.chat_id));
     if(window.cardsGone.has(chat.character.artifact_id))chat.card_available=false;return chat;}
    if(window.cardsGone.has(command.artifact_id))throw desktopError('character_profile_unavailable','Refresh the library and select a saved profile');
    const card=[vela,hostile].find(item=>item.artifact_id===command.artifact_id);
    const id='character-chat-'+String(chats.size+1).padStart(24,'0');
    const user=command.user_name||'You';
    const chat={chat_id:id,character:{artifact_id:card.artifact_id,content_sha256:card.content_sha256,name:card.name,summary:card.summary},
     card_available:true,user_name:user,provider_id:command.provider_id,model_id:command.model_id,
     messages:card.has_greeting?[{sequence:1,role:'character',text:`*looks up from a ledger* Hello, ${user}.`}]:[]};
    chats.set(id,chat);return copy(chat);
   },
   send_character_chat_message:async command=>{
    calls.push(['send',copy(command)]);
    if(window.holdReply)await new Promise(resolve=>{window.releaseReply=resolve;});
    else await new Promise(resolve=>setTimeout(resolve,150));
    window.releaseReply=null;
    if(window.stopNext){window.stopNext=false;throw desktopError('character_chat_stopped','You stopped the reply. Nothing was saved');}
    if(window.failNext){window.failNext=false;throw Object.assign(new Error('The selected provider timed out while responding'),{code:'provider_error'});}
    const chat=chats.get(command.chat_id);
    if(applied.has(command.operation_id))return copy(chat);
    if(chat.messages.length!==command.expected_message_count)throw desktopError('character_chat_stale','This chat changed elsewhere. Reopen it to see the latest messages');
    if(window.cardsGone.has(chat.character.artifact_id))throw desktopError('character_card_unavailable','This character card is no longer in your library, so the chat is read-only');
    const n=chat.messages.length;applied.add(command.operation_id);
    chat.messages.push({sequence:n+1,role:'user',text:command.text},{sequence:n+2,role:'character',text:`You said "${command.text}". *taps the ledger*`});
    if(window.loseReplyNext){window.loseReplyNext=false;throw Object.assign(new Error('The local connection was interrupted.'),{code:'outcome_unknown'});}
    return copy(chat);
   },
  };
 });
 return {page,errors};
}

const texts=page=>page.locator('#character-chat-log .cc-message p').allInnerTexts();

test('closing and reopening during a reply keeps its selection and draft locked until completion',async()=>{
 const browser=await chromium.launch({headless:true,channel:process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),args:['--disable-gpu']});
 try{
  const {page,errors}=await openApp(browser,{width:1280,height:860});
  await page.locator('#home-character-chat-btn').click();
  await page.locator('#character-chat-user-name').fill('Bee');
  await page.locator('#character-chat-start').click();
  await page.waitForFunction(()=>document.querySelectorAll('#character-chat-log .cc-message').length===1);
  const chatB=await page.evaluate(()=>[...window.chatStore.keys()][0]);
  await page.locator('#character-chat-user-name').fill('Aye');
  await page.locator('#character-chat-start').click();
  await page.waitForFunction(()=>window.chatStore.size===2 && document.getElementById('character-chat-log').innerText.includes('Aye'));
  const chatA=await page.evaluate(()=>[...window.chatStore.keys()][1]);
  await page.evaluate(()=>{window.holdReply=true;});
  await page.locator('#character-chat-input').fill('Pending message for A');
  await page.locator('#character-chat-input').press('Enter');
  await page.waitForFunction(()=>typeof window.releaseReply==='function');
  await page.locator('#character-chat-close').click();
  await page.locator('#home-character-chat-btn').click();
  await page.waitForFunction(()=>document.getElementById('character-chat-dialog').open &&
   document.getElementById('character-chat-status').textContent!=='Loading characters…');
  assert.equal(await page.locator('#character-chat-input').isDisabled(),true,'reopening must not release the pending send lock');
  assert.equal(await page.locator(`.cc-saved-chat[data-chat-id="${chatB}"]`).isDisabled(),true);
  assert.equal(await page.locator('#character-chat-start').isDisabled(),true);
  assert.equal(await page.locator('#character-chat-input').inputValue(),'Pending message for A');
  assert.equal(await page.locator(`.cc-saved-chat[data-chat-id="${chatA}"]`).getAttribute('aria-current'),'true');
  assert.equal(await page.locator('#character-chat-typing').isVisible(),true);
  await page.evaluate(()=>{window.holdReply=false;window.releaseReply();});
  await page.waitForFunction(()=>document.querySelectorAll('#character-chat-log .cc-message').length===3);
  await page.locator(`.cc-saved-chat[data-chat-id="${chatB}"]`).click();
  await page.waitForFunction(()=>document.getElementById('character-chat-log').innerText.includes('Bee'));
  await page.locator('#character-chat-input').fill('Draft for B');
  await page.locator('#character-chat-close').click();
  await page.locator('#home-character-chat-btn').click();
  await page.waitForFunction(()=>document.getElementById('character-chat-status').textContent!=='Loading characters…');
  assert.equal(await page.locator(`.cc-saved-chat[data-chat-id="${chatB}"]`).getAttribute('aria-current'),'true');
  assert.equal(await page.locator('#character-chat-input').inputValue(),'Draft for B');
  assert.deepEqual(await page.evaluate(()=>[...window.chatStore.values()].map(chat=>chat.messages.length)),[1,3]);
  assert.equal(await page.evaluate(()=>window.calls.filter(call=>call[0]==='send').length),1);
  assert.deepEqual(errors,[]);
 }finally{await browser.close();}
});

test('without a character it says how to get one, opens the import, and offers what came in',async()=>{
 const browser=await chromium.launch({headless:true,channel:process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),args:['--disable-gpu']});
 const shots=process.env.SYLVIA_QA_SCREENSHOTS;if(shots)fs.mkdirSync(shots,{recursive:true});
 try{
  const {page,errors}=await openApp(browser,{width:1280,height:860});
  const [vela]=await page.evaluate(async()=>{
   const {cards}=await window.chatTest.state.bridge.character_chat({action:'catalog'});
   cards.forEach(card=>window.cardsGone.add(card.artifact_id));return cards.map(card=>card.artifact_id);});
  await page.locator('#home-character-chat-btn').click();
  await page.getByText('No characters yet. Bring one in from SillyTavern, Marinara Engine or any character card file.').waitFor();
  assert.equal(await page.locator('#character-chat-empty').innerText(),'Bring in a character to start a chat.');
  assert.equal(await page.locator('#character-chat-card').isDisabled(),true);
  assert.equal(await page.locator('#character-chat-start').isDisabled(),true);
  if(shots)await page.screenshot({path:path.join(shots,'character-chat-none.png')});
  await page.locator('#character-chat-bring-in').click();
  await page.locator('#world-import-choose').waitFor();
  await page.evaluate(id=>window.cardsGone.delete(id),vela);
  await page.locator('#world-import-close').click();
  await page.waitForFunction(()=>!document.getElementById('character-chat-start').disabled);
  assert.deepEqual(await page.locator('#character-chat-card option').allInnerTexts(),['Vela']);
  assert.equal(await page.locator('#character-chat-empty').innerText(),'Choose a character to start a chat, or open a saved one.');
  // Leaving the import for a campaign leaves the chat as well.
  await page.locator('#character-chat-bring-in').click();
  await page.evaluate(()=>document.getElementById('world-import-campaign').click());
  await page.waitForFunction(()=>!document.getElementById('character-chat-dialog').open);
  assert.deepEqual(errors,[]);
 }finally{await browser.close();}
});

test('starting with a character leaves the chat that was open',async()=>{
 const browser=await chromium.launch({headless:true,channel:process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),args:['--disable-gpu']});
 try{
  for(const viewport of [{width:1280,height:860},{width:420,height:860}]){
   const {page,errors}=await openApp(browser,viewport);
   await page.locator('#home-character-chat-btn').click();
   await page.locator('#character-chat-start').click();
   await page.waitForFunction(()=>document.querySelectorAll('#character-chat-log .cc-message').length===1);
   const other=await page.locator('#character-chat-card option').nth(1).getAttribute('value');
   await page.locator('#character-chat-close').click();
   // As the import's last page does with the character it brought in.
   await page.evaluate(id=>{const chat=document.getElementById('world-import-chat');chat.dataset.character=id;chat.click();},other);
   await page.waitForFunction(id=>document.getElementById('character-chat-dialog').open&&
    document.getElementById('character-chat-card').value===id&&!document.getElementById('character-chat-start').disabled,other);
   assert.equal(await page.locator('#character-chat-conversation').isVisible(),false);
   assert.equal(await page.locator('#character-chat-card').isVisible(),true);
   assert.equal(await page.locator('.cc-saved-chat').count(),1,'the other chat is still saved');
   assert.deepEqual(errors,[]);await page.close();
  }
 }finally{await browser.close();}
});

test('pick a card, talk in character, survive a failed send, then reopen the saved chat',async()=>{
 const browser=await chromium.launch({headless:true,channel:process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),args:['--disable-gpu']});
 const shots=process.env.SYLVIA_QA_SCREENSHOTS;if(shots)fs.mkdirSync(shots,{recursive:true});
 try{
  const {page,errors}=await openApp(browser,{width:1280,height:860});
  await page.locator('#home-character-chat-btn').click();
  await page.waitForFunction(()=>document.getElementById('character-chat-dialog')?.open&&
   document.querySelectorAll('#character-chat-card option').length===2);
  // Card text is shown as text: the hostile name neither renders markup nor runs script.
  assert.deepEqual(await page.locator('#character-chat-card option').allInnerTexts(),['Vela','<img src=x onerror="window.pwned=1">']);
  assert.equal(await page.locator('#character-chat-dialog img').count(),0);
  assert.equal(await page.locator('#character-chat-model option:checked').innerText(),'Synthetic · Model B');
  assert.equal(await page.locator('#character-chat-card-summary').innerText(),'A travelling archivist.');
  if(shots)await page.locator('#character-chat-dialog').screenshot({path:path.join(shots,'character-chat-picker.png')});

  await page.locator('#character-chat-user-name').fill('Mira');
  await page.locator('#character-chat-start').click();
  await page.waitForFunction(()=>document.querySelectorAll('#character-chat-log .cc-message').length===1);
  const create=await page.evaluate(()=>window.calls.find(call=>call[1].action==='create')[1]);
  assert.equal(create.artifact_id,'character-profile-'+'1'.repeat(24)+'-'+'a'.repeat(16));
  assert.equal(create.expected_content_sha256,'a'.repeat(64));
  assert.deepEqual([create.provider_id,create.model_id,create.user_name],['synthetic','model-b','Mira']);
  assert.equal(await page.locator('#character-chat-name').innerText(),'Vela');
  assert.deepEqual(await texts(page),['looks up from a ledger Hello, Mira.']);
  assert.equal(await page.locator('#character-chat-log .cc-character em').innerText(),'looks up from a ledger');

  // Keep this reply pending until the writing-state assertions have observed it.
  await page.evaluate(()=>{window.holdReply=true;});
  await page.locator('#character-chat-input').fill('Hi there');
  await page.locator('#character-chat-input').press('Enter');
  await page.waitForFunction(()=>!document.getElementById('character-chat-typing').hidden);
  assert.equal(await page.locator('#character-chat-typing').innerText(),'Vela is writing…');
  assert.equal(await page.locator('#character-chat-send').isDisabled(),true);
  await page.evaluate(()=>{window.holdReply=false;window.releaseReply();});
  await page.waitForFunction(()=>document.querySelectorAll('#character-chat-log .cc-message').length===3);
  assert.deepEqual((await texts(page)).slice(1),['Hi there','You said "Hi there". taps the ledger']);
  assert.equal(await page.locator('#character-chat-input').inputValue(),'');
  assert.equal(await page.locator('#character-chat-typing').isVisible(),false);

  // A failed reply keeps the text, saves nothing, and an unchanged resend keeps its identity.
  await page.evaluate(()=>{window.failNext=true;});
  await page.locator('#character-chat-input').fill('Tell me about the archive.');
  await page.locator('#character-chat-send').click();
  await page.waitForFunction(()=>/not sent/.test(document.getElementById('character-chat-status').textContent));
  assert.match(await page.locator('#character-chat-status').innerText(),/timed out/);
  assert.equal(await page.locator('#character-chat-input').inputValue(),'Tell me about the archive.');
  assert.equal(await page.locator('#character-chat-log .cc-sending').count(),0);
  assert.equal((await texts(page)).length,3);
  await page.locator('#character-chat-send').click();
  await page.waitForFunction(()=>document.querySelectorAll('#character-chat-log .cc-message').length===5);
  const sends=await page.evaluate(()=>window.calls.filter(call=>call[0]==='send').map(call=>call[1]));
  assert.equal(sends.length,3);
  assert.equal(sends[1].operation_id,sends[2].operation_id);
  assert.notEqual(sends[0].operation_id,sends[1].operation_id);
  assert.deepEqual(sends.map(call=>call.expected_message_count),[1,3,3]);
  assert.equal(await page.locator('#character-chat-status').innerText(),'');
  if(shots)await page.locator('#character-chat-dialog').screenshot({path:path.join(shots,'character-chat-conversation.png')});

  // Close and reopen from Home: the saved chat is listed and opens with its whole history.
  await page.locator('#character-chat-close').click();
  assert.equal(await page.evaluate(()=>document.getElementById('character-chat-dialog').open),false);
  await page.locator('#home-character-chat-btn').click();
  await page.waitForFunction(()=>document.querySelectorAll('#character-chat-saved .cc-saved-chat').length===1);
  assert.match(await page.locator('#character-chat-saved .cc-saved-chat').innerText(),/Vela[\s\S]*taps the ledger/);
  await page.locator('#character-chat-saved .cc-saved-chat').click();
  await page.waitForFunction(()=>document.querySelectorAll('#character-chat-log .cc-message').length===5);
  assert.deepEqual((await texts(page)).slice(3),['Tell me about the archive.','You said "Tell me about the archive.". taps the ledger']);
  assert.equal(await page.evaluate(()=>window.pwned),undefined);
  assert.deepEqual(errors,[]);
 }finally{await browser.close();}
});

test('narrow windows switch between the list and the chat, and a removed card is read-only',async()=>{
 const browser=await chromium.launch({headless:true,channel:process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),args:['--disable-gpu']});
 const shots=process.env.SYLVIA_QA_SCREENSHOTS;
 try{
  const {page,errors}=await openApp(browser,{width:390,height:780});
  await page.evaluate(()=>window.addReadOnlyChat());
  await page.locator('#home-character-chat-btn').click();
  await page.waitForFunction(()=>document.querySelectorAll('#character-chat-saved .cc-saved-chat').length===1);
  assert.equal(await page.locator('#character-chat-side').isVisible(),true);
  assert.equal(await page.locator('#character-chat-back').isVisible(),false);
  await page.locator('#character-chat-saved .cc-saved-chat').click();
  await page.waitForFunction(()=>document.querySelectorAll('#character-chat-log .cc-message').length===2);
  assert.equal(await page.locator('#character-chat-side').isVisible(),false);
  assert.equal(await page.locator('#character-chat-back').isVisible(),true);
  assert.match(await page.locator('#character-chat-summary').innerText(),/no longer in your library/);
  assert.equal(await page.locator('#character-chat-input').isVisible(),false);
  assert.equal(await page.locator('#character-chat-send').isVisible(),false);
  const size=await page.locator('#character-chat-dialog').evaluate(el=>({scroll:el.scrollWidth,client:el.clientWidth}));
  assert(size.scroll<=size.client+1,'Character chat overflows a narrow window');
  if(shots)await page.screenshot({path:path.join(shots,'character-chat-narrow.png')});
  await page.locator('#character-chat-back').click();
  assert.equal(await page.locator('#character-chat-side').isVisible(),true);
  assert.equal(await page.locator('#character-chat-conversation').isVisible(),false);
  assert.deepEqual(errors,[]);
 }finally{await browser.close();}
});


test('lost replies, another window, a removed card and a stale card list all recover without losing text',async()=>{
 const browser=await chromium.launch({headless:true,channel:process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),args:['--disable-gpu']});
 const shots=process.env.SYLVIA_QA_SCREENSHOTS;
 try{
  const {page,errors}=await openApp(browser,{width:1280,height:860});
  const vela='character-profile-'+'1'.repeat(24)+'-'+'a'.repeat(16);
  await page.locator('#home-character-chat-btn').click();
  await page.waitForFunction(()=>document.querySelectorAll('#character-chat-card option').length===2);
  await page.locator('#character-chat-start').click();
  await page.waitForFunction(()=>document.querySelectorAll('#character-chat-log .cc-message').length===1);
  const input=page.locator('#character-chat-input');
  const sends=()=>page.evaluate(()=>window.calls.filter(call=>call[0]==='send').map(call=>call[1]));

  // 1. The owner saved the message but the reply was lost: say so, keep the text, and an
  //    unchanged resend returns the saved messages once.
  await page.evaluate(()=>{window.loseReplyNext=true;});
  await input.fill('Did you get this?');
  await input.press('Enter');
  await page.waitForFunction(()=>/could not confirm/.test(document.getElementById('character-chat-status').textContent));
  assert.equal(await input.inputValue(),'Did you get this?');
  assert.equal((await texts(page)).length,1);
  await page.locator('#character-chat-send').click();
  await page.waitForFunction(()=>document.querySelectorAll('#character-chat-log .cc-message').length===3);
  let sent=await sends();
  assert.equal(sent[0].operation_id,sent[1].operation_id);
  assert.deepEqual((await texts(page)).slice(1),['Did you get this?','You said "Did you get this?". taps the ledger']);
  assert.equal(await page.evaluate(()=>[...window.chatStore.values()][0].messages.length),3);
  assert.equal(await input.inputValue(),'');

  // 2. Another window added messages: the send is refused, the chat reloads, the text stays.
  await page.evaluate(()=>{const chat=[...window.chatStore.values()][0];
   chat.messages.push({sequence:4,role:'user',text:'From the other window'},{sequence:5,role:'character',text:'Hello again.'});});
  await input.fill('Still there?');
  await page.locator('#character-chat-send').click();
  await page.waitForFunction(()=>/changed in another window/.test(document.getElementById('character-chat-status').textContent));
  assert.deepEqual((await texts(page)).slice(3),['From the other window','Hello again.']);
  assert.equal(await input.inputValue(),'Still there?');
  await page.locator('#character-chat-send').click();
  await page.waitForFunction(()=>document.querySelectorAll('#character-chat-log .cc-message').length===7);
  sent=await sends();
  assert.equal(sent.at(-1).expected_message_count,5);
  assert.notEqual(sent.at(-1).operation_id,sent.at(-2).operation_id);

  // 3. The card was removed while the chat was open: the chat turns read-only, text kept.
  await page.evaluate(id=>window.cardsGone.add(id),vela);
  await input.fill('Are you still here?');
  await page.locator('#character-chat-send').click();
  await page.waitForFunction(()=>/no longer in your library/.test(document.getElementById('character-chat-status').textContent));
  assert.equal(await input.inputValue(),'Are you still here?');
  assert.equal(await input.isDisabled(),true);
  assert.equal(await page.locator('#character-chat-send').isDisabled(),true);
  assert.match(await page.locator('#character-chat-summary').innerText(),/no longer in your library/);
  assert.equal((await texts(page)).length,7);
  if(shots)await page.locator('#character-chat-dialog').screenshot({path:path.join(shots,'character-chat-card-removed.png')});

  // 4. Starting from a stale card list: the list refreshes and the removed card is gone.
  await page.locator('#character-chat-card').selectOption(vela);
  await page.locator('#character-chat-start').click();
  await page.waitForFunction(()=>/changed or was removed/.test(document.getElementById('character-chat-status').textContent));
  assert.deepEqual(await page.locator('#character-chat-card option').allInnerTexts(),['<img src=x onerror="window.pwned=1">']);
  assert.equal(await page.evaluate(()=>window.chatStore.size),1);
  assert.deepEqual(errors,[]);
 }finally{await browser.close();}
});

test('a reply that cannot start shows the retry wait, and Stop keeps the text unsaved',async()=>{
 const browser=await chromium.launch({headless:true,channel:process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),args:['--disable-gpu']});
 try{
  const {page,errors}=await openApp(browser,{width:1280,height:860});
  await page.locator('#home-character-chat-btn').click();
  await page.locator('#character-chat-start').click();
  await page.waitForFunction(()=>document.querySelectorAll('#character-chat-log .cc-message').length===1);
  await page.evaluate(()=>{window.holdReply=true;window.retrying='unreachable';});
  await page.locator('#character-chat-input').fill('Are you there?');
  await page.locator('#character-chat-input').press('Enter');
  await page.waitForFunction(()=>document.getElementById('character-chat-typing').textContent==="Can't reach Synthetic, retrying…");
  // A wait the service asked for says until when, in the page's own clock format.
  const clock=await page.evaluate(()=>{
   window.againAt=Math.floor(Date.now()/1000)+3660;window.retrying='rate_limited';
   return new Date(window.againAt*1000).toLocaleTimeString(undefined,{hour:'numeric',minute:'2-digit'});
  });
  await page.waitForFunction(said=>document.getElementById('character-chat-typing').textContent===said,
   `Synthetic asked Sylvia to slow down. Trying again at ${clock}.`);
  assert.equal(await page.locator('#character-chat-send').isVisible(),false);
  await page.locator('#character-chat-stop').click();
  await page.waitForFunction(()=>/Stopped/.test(document.getElementById('character-chat-status').textContent));
  assert.equal(await page.locator('#character-chat-status').innerText(),'Stopped. Nothing was saved, and your text is still here.');
  assert.equal(await page.locator('#character-chat-input').inputValue(),'Are you there?');
  assert.equal(await page.locator('#character-chat-typing').isVisible(),false);
  assert.equal(await page.locator('#character-chat-stop').isVisible(),false);
  assert.equal(await page.locator('#character-chat-send').isVisible(),true);
  assert.equal((await texts(page)).length,1,'nothing stopped is saved');
  const [send,stop]=await page.evaluate(()=>[window.calls.find(call=>call[0]==='send')[1],
   window.calls.find(call=>call[1].action==='stop_reply')[1]]);
  assert.equal(stop.operation_id,send.operation_id,'Stop names the reply\'s own message');
  assert.deepEqual(errors,[]);
 }finally{await browser.close();}
});
