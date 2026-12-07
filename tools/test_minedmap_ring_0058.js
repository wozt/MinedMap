const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path');
const s=fs.readFileSync(path.join(__dirname,'../plugins/minedmap-pumpkin/src/preview.js'),'utf8');
function section(a,b){const i=s.indexOf(a),j=s.indexOf(b,i);assert.ok(i>=0&&j>i);return s.slice(i,j);}
const {lodPlan,projectRange,coversCell}=new Function('const NATIVE_MIN=-5;'+section('const IO_LIMIT=','// 0058: visible first')+';return {lodPlan,projectRange,coversCell}')();
for(let z=-5;z<=3;z++)for(const r of [{min:{x:-2,y:-3},max:{x:1,y:0}},{min:{x:0,y:0},max:{x:3,y:3}},{min:{x:-4,y:-4},max:{x:-1,y:-1}}]){
 const p=lodPlan(r,z),coarse=Math.max(-5,z-2);assert.deepEqual(p.levels,[z,coarse]);assert.equal(p.ranges.length,2);
 const outer=p.ranges[1];for(const [k,c] of p.cells){assert.equal(c.rank,1);assert.equal(c.z,coarse);assert.equal(k,`${c.z}/${c.x}/${c.y}`);assert.ok(!coversCell(r,z,c));}
 for(let y=outer.min.y;y<=outer.max.y;y++)for(let x=outer.min.x;x<=outer.max.x;x++){const c={x,y,z:coarse};assert.equal(p.cells.has(`${coarse}/${x}/${y}`),!coversCell(r,z,c));}
}
assert.ok(!/\b(?:motion|predictOffset|predictedCells|lodMotion|samplePrediction)\b/.test(s));
assert.ok(s.includes('IO_LIMIT=16,PREFETCH_CONCURRENCY=4'));assert.ok(s.includes('active<IO_LIMIT'));assert.ok(s.includes('activePeripheral>=PREFETCH_CONCURRENCY'));assert.ok(s.includes('j.priority()===0'));assert.ok(s.includes('if(!layer.isVisible(c)){deferredChildren=true;return Promise.resolve([]);}'));
const rect=new Function('const TILE=512;'+section('function transitionRect(','function paintTransition(')+';return transitionRect')();
assert.deepEqual(rect({x:-1,y:-1,z:-1},{x:-1,y:-1,z:1}),[384,384,128,128,0,0,512,512]);
const walk=new Function('const TILE=512;'+section('function fallbackRect(','function requestCell(')+';return walkFallback')();
(async()=>{let levels=[];const result=await walk([9,0,0,null],{valid:()=>true,hasHole:()=>true,draw:async()=>{},children:async n=>{levels.push(n[0]);return [[n[0]-1,0,0,null]];}});assert.deepEqual(levels,[9,8,7,6,5,4,3,2]);assert.ok(result.complete);console.log('0058 single ring, negative coordinates, Z9 clamp, direct promotion and recursive fallback: OK');})().catch(e=>{console.error(e);process.exitCode=1;});
