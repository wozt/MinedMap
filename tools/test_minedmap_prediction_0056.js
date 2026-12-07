const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path');
const s=fs.readFileSync(path.join(__dirname,'../plugins/minedmap-pumpkin/src/preview.js'),'utf8');
function section(a,b){const i=s.indexOf(a),j=s.indexOf(b,i);assert.ok(i>=0&&j>i);return s.slice(i,j);}
const {expandRange,warmCells,shrinkPixelRange,containsCell,predictedCells,predictOffset}=new Function('const TILE=512;'+section('const PREFETCH_MAX_TILES','function beginPrediction()')+';return {expandRange,warmCells,shrinkPixelRange,containsCell,predictedCells,predictOffset}')();
const range={min:{x:-2,y:-3},max:{x:1,y:0}},ring=warmCells(range),outer=expandRange(range,1);
assert.equal(ring.length,20);assert.equal(new Set(ring.map(c=>c.x+'/'+c.y)).size,20);
assert.ok(ring.every(c=>containsCell(outer,c)&&!containsCell(range,c)));
for(const [x,y] of [[-3,-4],[2,-4],[-3,1],[2,1]])assert.ok(ring.some(c=>c.x===x&&c.y===y));
assert.deepEqual(shrinkPixelRange({min:{x:0,y:0},max:{x:1000,y:500}},.3),{min:{x:300,y:150},max:{x:700,y:350}});
for(const [vx,vy] of [[1,0],[-1,0],[0,1],[0,-1],[1,1],[1,-1],[-1,1],[-1,-1]]){
 const [dx,dy]=predictOffset(vx*1e6,vy*1e6,vx*1e9,vy*1e9,.9),p=predictedCells(outer,dx,dy);
 assert.ok(p.length&&p.length<=24);assert.ok(p.every(c=>!containsCell(outer,c)&&containsCell(expandRange(outer,3),c)));
}
const inside=new Function(section('function insideFrame(','function debugPointer(')+';return insideFrame')();
const frame={left:10,top:20,right:110,bottom:120};assert.ok(inside(10,20,frame));assert.ok(!inside(110,50,frame));assert.ok(!inside(50,120,frame));
assert.ok(s.includes('predictedCells(expandRange(range,1)'));assert.ok(s.includes('if(motion.active&&motion.z===z)'));
assert.ok(s.includes('for(const p of warmCells(range))'));assert.ok(s.includes('d.finishDrag(true)'));
assert.ok(s.includes("map.on('dragstart',beginPrediction)"));assert.ok(!s.includes("map.on('mousemove',samplePrediction)"));
assert.ok(s.includes('activePredicted>=PREFETCH_CONCURRENCY'));assert.ok(s.includes('active<8'));
assert.ok(s.includes('j.priority()===0')&&s.includes('j.priority()===1')&&s.includes('j.priority()===2'));
assert.ok(s.includes('debugAllowed=v.show_prediction_debug===true'));
console.log('0056: 20-cell ring, negative coordinates, 8 directions beyond margin, frame geometry and priority wiring passed');
