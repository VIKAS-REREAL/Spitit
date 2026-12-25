// Run from the repo root after npm run build. Requires jsdom 26; no native APIs or network.
const {JSDOM}=require('jsdom');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const script=fs.readdirSync('dist/assets').find(x=>x.endsWith('.js'));
const dom=new JSDOM('<div id="root"></div>',{url:'https://tauri.localhost/',runScripts:'outside-only',pretendToBeVisual:true});
const w=dom.window;
const calls=[];
const key='gsk_test_not_a_real_secret';let stored='old', failSave=false;
w.__TAURI_INTERNALS__={
 metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},
 transformCallback:()=>Math.random(),
 async invoke(name,args){
  calls.push([name,args]);
  switch(name){
   case 'has_api_key':return Boolean(stored);
   case 'reveal_saved_api_key':return stored;
   case 'has_persistent_history':return false;
   case 'can_configure_autostart':return false;
   case 'test_api_key':return 'Connection verified';
   case 'save_api_key':if(failSave)throw 'simulated disk failure'; stored=args.apiKey;return;
   case 'get_history':
   case 'list_mics':return [];
   case 'plugin:event|listen':return Math.random();
   case 'open_windows_settings':return;
   default:return undefined;
  }
 }
};
w.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener(){}};
const delay=()=>new Promise(r=>setTimeout(r,60));
const text=()=>w.document.body.textContent;
async function click(label){const b=[...w.document.querySelectorAll('button')].find(x=>x.textContent.trim()===label);assert.ok(b,`missing ${label}`); b.click(); await delay();}
async function main(){
 w.eval(fs.readFileSync(`dist/assets/${script}`,'utf8'));
 await delay();
 await click('API Key');
 const input=w.document.querySelector('input[type=password]');
 assert.equal(input.value,'');
 assert.ok(!calls.some(([c])=>c==='reveal_saved_api_key'));
 await click('Show');
 assert.equal(input.value,'old');
 assert.equal(input.readOnly,true);
 assert.equal(input.type,'text');
 w.dispatchEvent(new w.Event('blur')); await delay();
 assert.equal(input.value,'');
 assert.equal(input.type,'password');
 assert.equal(input.readOnly,false);
 await click('Test Connection');
 assert.ok(calls.some(([c,a])=>c==='test_api_key'&&a.apiKey===''));
 Object.getOwnPropertyDescriptor(w.HTMLInputElement.prototype,'value').set.call(input,key);
 input.dispatchEvent(new w.Event('input',{bubbles:true})); await delay();
 failSave=true;
 await click('Save API Key'); assert.match(text(),/simulated disk failure/); assert.equal(stored,'old');
 failSave=false;
 await click('Save API Key'); assert.equal(stored,key); assert.equal(input.value,'');
 await click('Remove saved key'); assert.equal(stored,'');
 await click('System');
 const row=[...w.document.querySelectorAll('.win-card-row')].find(x=>x.textContent.includes('Launch on Windows Startup'));
 assert.equal(row.querySelector('input').disabled,true);
 assert.equal(row.querySelector('input').checked,false);
 assert.ok(!text().includes('Always Copy'));
 await click('Privacy policy');
 assert.ok(calls.some(([c,a])=>c==='open_windows_settings'&&a.uri==='https://github.com/VIKAS-REREAL/Spitit/blob/main/PRIVACY.md'));
 console.log('Dashboard smoke passed: explicit key reveal and blur masking, saved-key test, rejected and successful replacement, deletion, disabled MSIX startup and privacy route');
}
main().catch(e=>{console.error(e); process.exitCode=1;}).finally(()=>w.close());
