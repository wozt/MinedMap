
const assert=require('node:assert/strict'),fs=require('node:fs'),vm=require('node:vm');
const src=fs.readFileSync('plugins/minedmap-pumpkin/src/preview.js','utf8');
const a=src.indexOf('// 0072: authenticated text chat;'),b=src.indexOf('window.__minedmapReady0072=true;',a);
assert.ok(a>=0&&b>a);
const elements=new Map(),storage=new Map(),requests=[];let saves=0;
function element(){return {hidden:false,checked:false,value:'',textContent:'',children:[],handlers:{},scrollHeight:0,scrollTop:0,clientHeight:0,
 addEventListener(n,f){this.handlers[n]=f;},replaceChildren(){this.children=[];},append(x){this.children.push(x);},
 set innerHTML(_){throw Error('Chat must not use HTML');}};}
function el(id){if(!elements.has(id))elements.set(id,element());return elements.get(id);}
let response={recognized:false,authenticated:false,name:null,messages:[]};
const prefs={chat:true};const context=vm.createContext({document:{getElementById:el,createElement:element},prefs,
 sessionStorage:{getItem:k=>storage.get(k)||null,setItem:(k,v)=>storage.set(k,v),removeItem:k=>storage.delete(k)},
 savePreferences:()=>saves++,HTTP_TIMEOUT:8000,setInterval:()=>0,
 httpRead:async(path,kind,signal,ms,options)=>{requests.push({path,options});return path==='/chat/send'?{ok:true}:response;}});
vm.runInContext(src.slice(a,b),context);
const turn=()=>new Promise(r=>setImmediate(r));
const poll=()=>vm.runInContext('pollChat()',context);
const submit=id=>el(id).handlers.submit({preventDefault(){}});
(async()=>{
 await turn();assert.equal(el('chat-option').hidden,true);assert.equal(el('web-chat').hidden,true);
 response={recognized:true,authenticated:false,name:null,messages:[]};await poll();
 assert.equal(el('chat-option').hidden,false);assert.equal(el('chat-link-form').hidden,false);assert.equal(el('chat-send-form').hidden,true);
 el('chat-key').value='bad';submit('chat-link-form');assert.equal(storage.size,0);
 const key='a'.repeat(64);response={recognized:true,authenticated:true,name:'Player',messages:[{source:'minecraft',name:'Player',text:'<img src=x onerror=alert(1)>'}]};
 el('chat-key').value=key;submit('chat-link-form');await turn();
 assert.equal(requests.at(-1).options.headers.Authorization,'Bearer '+key);assert.equal(storage.get('minedmap.chat.token'),key);
 assert.equal(el('chat-link-form').hidden,true);assert.equal(el('chat-send-form').hidden,false);
 assert.equal(el('chat-log').children[0].textContent,'[Minecraft] Player: <img src=x onerror=alert(1)>');
 el('show-chat-prompt').checked=false;el('show-chat-prompt').onchange();assert.equal(el('web-chat').hidden,true);assert.equal(prefs.chat,false);assert.equal(saves,1);
 el('show-chat-prompt').checked=true;el('show-chat-prompt').onchange();assert.equal(el('web-chat').hidden,false);
 let before=requests.length;el('chat-message').value='/stop';await submit('chat-send-form');assert.equal(requests.length,before);
 el('chat-message').value='Bonjour';await submit('chat-send-form');await turn();
 const send=requests.find(x=>x.path==='/chat/send');assert.ok(send);assert.equal(send.options.method,'POST');assert.equal(send.options.headers.Authorization,'Bearer '+key);assert.equal(send.options.body,'Bonjour');
 response={recognized:false,authenticated:false,name:null,messages:[]};await poll();assert.equal(el('web-chat').hidden,true);assert.equal(el('chat-option').hidden,true);assert.equal(el('chat-log').children.length,0);
 response={recognized:true,authenticated:false,name:null,messages:[]};await poll();assert.equal(storage.size,0);assert.equal(el('chat-send-form').hidden,true);
 assert.ok(!fs.readFileSync('plugins/minedmap-pumpkin/src/chat.rs','utf8').includes('execute_command('));
 console.log('0072: hidden unknown clients, key pairing, text-only rendering, preference toggle, POST and expired session passed');
})().catch(e=>{console.error(e);process.exitCode=1;});
