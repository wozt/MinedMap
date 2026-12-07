const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path');
const src=fs.readFileSync(path.join(__dirname,'../plugins/minedmap-pumpkin/src/preview.js'),'utf8');
function section(a,b){const i=src.indexOf(a),j=src.indexOf(b,i);assert.ok(i>=0&&j>i);return src.slice(i,j);}
const {httpRead}=new Function('fetch',section('const HTTP_TIMEOUT=','function json(')+';return {httpRead}')(async (url,{signal})=>{
 if(url==='/ok')return {ok:true,json:async()=>({ok:true})};
 if(url==='/missing')return {ok:false,status:404};
 // Headers already received, stalled response body. Must also be aborted.
 return {ok:true,json:()=>new Promise((resolve,reject)=>{if(signal.aborted)return reject(new Error('abort'));signal.addEventListener('abort',()=>reject(new Error('abort')),{once:true});})};
});
const {queueIO,state}=new Function('const IO_LIMIT=8,PREFETCH_CONCURRENCY=2;'+section('const jobs=[];','function fetchTile(')+';return {queueIO,state:()=>({active,activePeripheral})}')();
const turn=()=>new Promise(r=>setImmediate(r));
(async()=>{
 assert.deepEqual(await httpRead('/ok','json'),{ok:true});
 await assert.rejects(httpRead('/missing','json'),/^Error: 404$/);
 await assert.rejects(httpRead('/stuck','json',undefined,20),/HTTP timeout/);
 const abort=new AbortController();const stopped=httpRead('/stuck','json',abort.signal,500);abort.abort();await assert.rejects(stopped,/abort/);
 const started=[],finish=[],tasks=[],c=new AbortController();
 const enqueue=(id,rank)=>{tasks.push(queueIO(()=>new Promise(r=>{started.push(id);finish.push({id,r});}),c.signal,()=>rank));};
 for(let i=0;i<10;i++)enqueue('v'+i,0);for(let i=0;i<4;i++)enqueue('p'+i,1);
 await turn();assert.equal(state().active,8);assert.equal(state().activePeripheral,0);assert.ok(started.every(x=>x.startsWith('v')));
 for(let i=0;i<8;i++)finish.find(x=>x.id==='v'+i).r(i);await turn();assert.equal(state().active,2);assert.equal(state().activePeripheral,0);assert.equal(started.length,10);
 finish.find(x=>x.id==='v8').r(8);finish.find(x=>x.id==='v9').r(9);await turn();assert.equal(state().active,2);assert.equal(state().activePeripheral,2);
 finish.find(x=>x.id==='p0').r(0);finish.find(x=>x.id==='p1').r(1);await turn();assert.equal(state().active,2);assert.equal(state().activePeripheral,2);
 finish.find(x=>x.id==='p2').r(2);finish.find(x=>x.id==='p3').r(3);await Promise.all(tasks);await turn();assert.equal(state().active,0);
 const h=fs.readFileSync(path.join(__dirname,'../plugins/minedmap-pumpkin/src/preview.html'),'utf8');
 assert.ok(h.includes('/preview-0059.js')&&h.includes('script.onerror')&&h.includes('attempt<3')&&h.includes('Ring debug'));
 assert.ok(src.includes('this.visiblePending()')&&src.includes('lastStatusAt')&&src.includes('reportError(')&&src.includes('window.__minedmapReady0059=true'));
 assert.equal((src.match(/\bfetch\(/g)||[]).length,1);
 console.log('0059: body timeout, cancellation, HTTP errors, 8/2 queue, strict visible priority and startup wiring passed');
})().catch(e=>{console.error(e);process.exitCode=1;});
