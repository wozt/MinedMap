const assert=require('node:assert/strict');
const fs=require('node:fs');const path=require('node:path');
const s=fs.readFileSync(path.join(__dirname,'../plugins/minedmap-pumpkin/src/preview.js'),'utf8');
const code=s.slice(s.indexOf('async function runWaves('),s.indexOf('let wavePending='));
const run=new Function(code+';return runWaves;')();
(async()=>{
 const events=[],release=[];
 const entries=[0,1].map(id=>({root:[3,id,0,1],complete:true,rootOpaque:false,options:{
 valid:()=>true,hasHole:()=>true,
 draw:async n=>{events.push(`start:${n[0]}:${id}`);if(n[0]===3)await new Promise(r=>release[id]=r);events.push(`end:${n[0]}:${id}`);},
 children:async n=>[[n[0]-1,id,0,1]]}}));
 const p=run(entries);assert.deepEqual(events,['start:3:0','start:3:1']);release[0]();await new Promise(r=>setImmediate(r));assert.equal(events.some(x=>x.startsWith('start:2')),false);release[1]();await p;
 assert.ok(events.indexOf('start:2:0')>events.indexOf('end:3:1'));
 assert.ok(events.indexOf('start:1:0')>events.indexOf('end:2:1'));
 assert.ok(entries.every(e=>e.complete));
 console.log('0060 global wave barrier and immediate draw completion OK');
})().catch(e=>{console.error(e);process.exitCode=1;});
