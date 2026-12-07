// Execute actual pure helpers and asynchronous fallback traversal from preview.js.
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path');
const s=fs.readFileSync(path.join(__dirname,'../plugins/minedmap-pumpkin/src/preview.js'),'utf8');
function section(a,b){const i=s.indexOf(a),j=s.indexOf(b,i);assert.ok(i>=0&&j>i);return s.slice(i,j);}
const {predictOffset,predictedCells,walkFallback,hasAlphaHole,fallbackRect}=new Function('const TILE=512;'+section('const PREFETCH_MAX_TILES','function beginPrediction()')+section('function fallbackRect(','function requestCell(')+';return {predictOffset,predictedCells,walkFallback,hasAlphaHole,fallbackRect}')();
const r={min:{x:-2,y:-3},max:{x:1,y:0}};
for(const [vx,vy] of [[1,0],[-1,0],[0,1],[0,-1],[1,1],[1,-1],[-1,1],[-1,-1]]){
 const [dx,dy]=predictOffset(vx*1e6,vy*1e6,vx*1e9,vy*1e9,.9);
 assert.ok(Math.hypot(dx,dy)<=1536.00001);assert.equal(Math.sign(dx),vx);assert.equal(Math.sign(dy),vy);
 const p=predictedCells(r,dx,dy);assert.ok(p.length&&p.length<=24);
 for(const c of p){assert.ok(c.x>=r.min.x-3&&c.x<=r.max.x+3&&c.y>=r.min.y-3&&c.y<=r.max.y+3);assert.ok(!(c.x>=r.min.x&&c.x<=r.max.x&&c.y>=r.min.y&&c.y<=r.max.y));if(vx>0)assert.ok(c.x>=r.min.x);if(vx<0)assert.ok(c.x<=r.max.x);if(vy>0)assert.ok(c.y>=r.min.y);if(vy<0)assert.ok(c.y<=r.max.y);}
}
assert.deepEqual(predictOffset(0,0,999,999,.5),[0,0]);assert.deepEqual(predictedCells(r,0,0),[]);
assert.ok(hasAlphaHole(Uint8Array.from([1,2,3,255,1,2,3,0])));assert.ok(!hasAlphaHole(Uint8Array.from([1,2,3,255])));
assert.deepEqual(fallbackRect(6,{x:-1,y:-1},5,-2,-1),[0,256,256,256]);
assert.deepEqual(fallbackRect(9,{x:-1,y:0},1,-1,255),[510,510,2,2]);
assert.ok(s.includes("map.on('dragstart',beginPrediction)"));assert.ok(s.includes("map.on('drag',samplePrediction)"));assert.ok(s.includes("map.on('dragend zoomstart',endPrediction)"));assert.ok(!s.includes("map.on('mousemove',samplePrediction)"));
assert.ok(s.includes('activePredicted>=PREFETCH_CONCURRENCY'));assert.ok(s.includes('active<8'));assert.ok(s.includes("globalCompositeOperation='destination-over'"));assert.ok(s.includes("globalCompositeOperation='source-atop'"));
(async()=>{
 let requests=[],draws=[],filled=new Set();const root=[9,0,0,'root'];
 const result=await walkFallback(root,{valid:()=>true,hasHole:n=>!filled.has(n[0]+'/'+n[1]+'/'+n[2]),draw:async n=>{draws.push(n[0]);if(n[0]===1||n[1]===1)filled.add(n[0]+'/'+n[1]+'/'+n[2]);},children:async n=>{requests.push(n[0]);if(n[0]===9)return [[8,0,0,null],[8,1,0,'opaque']];return [[n[0]-1,n[1]*2,n[2]*2,n[0]===2?'base':null]];}});
 assert.deepEqual(requests,[9,8,7,6,5,4,3,2]);assert.deepEqual(draws,[9,8,1]);assert.ok(result.complete&&!result.rootOpaque);
 const opaque=await walkFallback([6,0,0,'opaque'],{valid:()=>true,hasHole:()=>!filled.has('opaque'),draw:async()=>filled.add('opaque'),children:async()=>{throw Error('opaque tile must not descend');}});assert.ok(opaque.complete&&opaque.rootOpaque);
 let descend=false;const race=await walkFallback([6,0,0,'stale'],{valid:()=>true,hasHole:()=>true,draw:async()=>{throw Error('404')},children:async()=>{descend=true;return [];}});assert.ok(descend&&!race.complete);
 console.log('0055: Z9 to Z1 recursive sparse fallback, alpha holes, 8 directions, 3-tile bound passed');
})().catch(e=>{console.error(e);process.exitCode=1;});
