const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path');
const s=fs.readFileSync(path.join(__dirname,'../plugins/minedmap-pumpkin/src/preview.js'),'utf8');
function section(a,b){const i=s.indexOf(a),j=s.indexOf(b,i);assert.ok(i>=0&&j>i);return s.slice(i,j);}
const {lodPlan,lodLevels,projectRange,coversCell,containsCell,predictOffset}=new Function('const NATIVE_MIN=-5,TILE=512;'+section('const PREFETCH_MAX_TILES','function beginPrediction()')+';return {lodPlan,lodLevels,projectRange,coversCell,containsCell,predictOffset}')();
const range={min:{x:-2,y:-3},max:{x:1,y:0}};
assert.deepEqual(projectRange(range,1,0),{min:{x:-1,y:-2},max:{x:0,y:0}});
assert.deepEqual(projectRange({min:{x:-1,y:-1},max:{x:-1,y:-1}},3,0),{min:{x:-1,y:-1},max:{x:-1,y:-1}});
for(let z=-5;z<=3;z++){
 const p=lodPlan(range,z),[n,z1,z2,z3]=lodLevels(z);assert.equal(n,z);assert.equal(z1,Math.max(-5,z-1));assert.equal(z2,Math.max(-5,z-2));assert.equal(z3,Math.max(-5,z-3));
 assert.ok(p.cells.size>0);assert.ok([...p.cells.values()].every(c=>c.rank===1&&c.z===z1||c.rank===2&&c.z===z2));
 for(const [k,c] of p.cells){assert.equal(k,`${c.z}/${c.x}/${c.y}`);assert.ok(!(c.z===z&&containsCell(range,c)));}
 for(const [vx,vy] of [[1,0],[-1,0],[0,1],[0,-1],[1,1],[1,-1],[-1,1],[-1,-1]]){
  const [dx,dy]=predictOffset(vx*1e6,vy*1e6,0,0,.5),q=lodPlan(range,z,dx,dy),pred=[...q.cells.values()].filter(c=>c.rank===3),r=q.ranges[3];
  assert.ok(pred.length&&pred.length<=24);assert.ok(pred.every(c=>c.z===z3&&c.x>=r.min.x-3&&c.x<=r.max.x+3&&c.y>=r.min.y-3&&c.y<=r.max.y+3));
  assert.ok(pred.every(c=>!coversCell(q.ranges[2],z2,c)));assert.equal(new Set(q.cells.keys()).size,q.cells.size);
  for(const [k,c] of p.cells)assert.equal(q.cells.get(k).rank,c.rank);
 }
}
const p=lodPlan({min:{x:0,y:0},max:{x:3,y:3}},1);assert.equal(p.levels[1],0);assert.equal(p.levels[2],-1);assert.ok([...p.cells.values()].some(c=>c.rank===1&&c.z===0));assert.ok([...p.cells.values()].some(c=>c.rank===2&&c.z===-1));
const rect=new Function('const TILE=512;'+section('function transitionRect(','function paintTransition(')+';return transitionRect')();
assert.deepEqual(rect({x:-1,y:-1,z:-2},{x:-1,y:-1,z:1}),[448,448,64,64,0,0,512,512]);
assert.deepEqual(rect({x:0,y:0,z:-2},{x:3,y:4,z:1}),[192,256,64,64,0,0,512,512]);
assert.equal(rect({x:0,y:0,z:-2},{x:-1,y:0,z:1}),null);
// Execute the actual promotion method against a fake canvas; no intermediate requests.
const seed=new Function('const light={checked:false};const TILE=512;'+section('function transitionRect(','function paintTransition(')+';return ({'+section(' seedCell(item){',' makeCell(c,attached){')+'}).seedCell')();
const calls=[],ctx={drawImage:(...a)=>calls.push(a),globalCompositeOperation:'source-over'},old={c:{x:0,y:0,z:-2},lit:false,version:'ready',canvas:{width:512},paintId:1},target={c:{x:3,y:4,z:1},canvas:{getContext:()=>ctx},paintId:0};
const layer={cells:new Map([['old',old],['target',target]]),isVisible:()=>true,key:c=>`${c.z}/${c.x}/${c.y}`};seed.call(layer,target);assert.equal(calls.length,1);assert.deepEqual(calls[0].slice(1),[192,256,64,64,0,0,512,512]);assert.equal(target.provisional,true);assert.equal(ctx.globalCompositeOperation,'source-over');seed.call(layer,target);assert.equal(calls.length,1);
const point=(x,y)=>({x,y,subtract(p){return point(x-p.x,y-p.y);}});let pos;const fakeL={point,DomUtil:{setPosition:(el,p)=>{pos=p;}}},fakeMap={getZoomScale:(a,b)=>2**(a-b),getZoom:()=>1.5,getPixelOrigin:()=>point(100,-200)};
const place=new Function('L','map','markDebugCell','const TILE=512,NATIVE_MIN=-5;return ({'+section(' positionCell(item){',' // Reuse already painted')+'}).positionCell')(fakeL,fakeMap,()=>{});
const wrapper={style:{}},coarse={c:{x:-2,y:3,z:-1},attached:false,wrapper};place.call({disposing:false},coarse);const f=2**2.5;assert.ok(Math.abs(pos.x-(-2*512*f-100))<1e-8);assert.ok(Math.abs(pos.y-(3*512*f+200))<1e-8);assert.ok(Math.abs(parseFloat(wrapper.style.width)-512*f)<1e-8);
assert.ok(s.includes('const {c,canvas}=item,level=4-c.z'));assert.ok(s.includes('if(!layer.isVisible(c)){deferredChildren=true;return Promise.resolve([]);}'));assert.ok(s.includes('item.version===version&&(!item.nativeOnly||!layer.isVisible(c))'));assert.ok(s.includes('if(pred&&info.rev==null)'));assert.ok(s.includes('if(!item.provisional||result.rootOpaque)dest.clearRect'));assert.ok(s.includes('const priority=()=>!valid()?4:layer.isVisible(c)?0:layer.rank(c)'));
assert.ok(s.includes('jobs[i].priority()>3')&&s.includes('j.priority()===3'));assert.ok(s.includes('activePredicted>=PREFETCH_CONCURRENCY')&&s.includes('active<8'));
assert.ok(s.includes('if(!item.attached){this.releaseCell(item);this.cells.delete(k);}'));assert.ok(s.indexOf('if(enabled)for(let y=view.min.y')<s.indexOf('if(enabled)for(const item of this.cells.values())if(this.isVisible(item.c))this.seedCell(item)'));assert.ok(s.includes('map.on(\'dragstart\',beginPrediction)'));assert.ok(s.includes('motion.active&&motion.z===z'));
console.log('0057: physical ring levels, Z9 clamp, 8 directions, negative coords, direct coarse-to-native promotion and priority passed');
