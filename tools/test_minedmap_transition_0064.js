const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path');
const s=fs.readFileSync(path.join(__dirname,'../plugins/minedmap-pumpkin/src/preview.js'),'utf8');
function section(a,b){const i=s.indexOf(a),j=s.indexOf(b,i);assert.ok(i>=0&&j>i,a);return s.slice(i,j);}
const h=new Function('const TILE=512,lodKey=c=>`${c.z}/${c.x}/${c.y}`;'+section('const ZOOM_TRANSITION_MAX_SIDE=','const Terrain=')+';return {zoomSnapshotGeometry,snapshotTileRect,snapshotBounds,snapshotSubtract,snapshotAdd,snapshotErase,eraseSnapshotTile,snapshotClip,snapshotCarry,snapshotSource}')();
const g=h.zoomSnapshotGeometry({x:0,y:0},{x:1024,y:1024},1);assert.deepEqual(g,{x:-512,y:-512,w:1024,h:1024,width:1024,height:1024,sx:1,sy:1});
const big=h.zoomSnapshotGeometry({x:0,y:0},{x:10000,y:8000},.5);assert.ok(big.width*big.height<=4194304&&big.width<=4096&&big.height<=4096);
const clears=[],draws=[],make=(geom=g,z=0)=>({...geom,z,canvas:{width:geom.width,height:geom.height,remove(){}},ctx:{clearRect:(...a)=>clears.push(a),drawImage:(...a)=>draws.push(a)},remaining:[]});
const area=s=>s.remaining.reduce((n,r)=>n+(r[2]-r[0])*(r[3]-r[1]),0);
const snap=make();h.snapshotAdd(snap,[0,0,512,512]);h.snapshotAdd(snap,[0,0,512,512]);assert.equal(area(snap),512**2);
assert.deepEqual(h.snapshotTileRect(snap,{x:-1,y:-1,z:1}),[256,256,256,256]);
h.eraseSnapshotTile(snap,{x:-1,y:-1,z:1});assert.deepEqual(clears.pop(),[256,256,256,256]);assert.equal(area(snap),3*256**2);
// Repeated zoom carries unresolved pixels, not the erased quadrant.
const next=make(g,0);h.snapshotCarry(snap,next);assert.equal(area(next),area(snap));assert.equal(draws.length,1);
const scaled=make({x:-1024,y:-1024,w:2048,h:2048,width:1024,height:1024,sx:.5,sy:.5},1);h.snapshotCarry(snap,scaled);assert.equal(area(scaled),area(snap));
h.snapshotClip(next,[0,0,256,512]);assert.equal(area(next),256*512);h.snapshotClip(next,null);assert.equal(area(next),0);
for(const c of [{x:-2,y:-2,z:1},{x:-1,y:-2,z:1},{x:-2,y:-1,z:1}])h.eraseSnapshotTile(snap,c);assert.equal(area(snap),0);
const item={c:{x:0,y:0,z:0},canvas:{width:512,style:{}},version:'ok',lit:false,wasVisible:true,provisional:false};assert.ok(h.snapshotSource(item,0,new Map(),false));item.provisional=true;assert.ok(!h.snapshotSource(item,0,new Map(),false));item.provisional=false;item.version=null;item.fallback=true;assert.ok(h.snapshotSource(item,0,new Map(),false));item.canvas.style.visibility='hidden';assert.ok(!h.snapshotSource(item,0,new Map(),false));
const methods=new Function('eraseSnapshotTile',`return ({${section(' dropZoomSnapshot(){',' releaseCell(item){')}})`)(h.eraseSnapshotTile);
const a=make();a.target=1;h.snapshotAdd(a,[256,256,512,512]);const layer={zoomSnapshot:a,_tileZoom:1,isVisible:()=>true,dropZoomSnapshot:methods.dropZoomSnapshot};
methods.resolveZoomSnapshot.call(layer,{c:{x:-1,y:-1,z:0}});assert.equal(layer.zoomSnapshot,a);methods.resolveZoomSnapshot.call(layer,{c:{x:-1,y:-1,z:1}});assert.equal(layer.zoomSnapshot,null);assert.equal(a.canvas.width,0);
assert.ok(!s.includes('ZOOM_TRANSITION_MS'));assert.ok(!s.includes('snap.timer'));assert.ok(s.includes('snapshotCarry(old,snap)'));assert.ok(s.includes('this.clipZoomSnapshot()'));assert.ok(s.includes('if(!deferredChildren)layer.resolveZoomSnapshot(item)'));assert.ok(s.includes('if(visible)this.resolveZoomSnapshot?.(item)'));
console.log('0064: coverage subtraction, partial replacement, successive zoom, clipping, empty coverage and disposal passed');
