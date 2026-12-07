'use strict';
// 0035: the physical zoom is retained at half steps. Virtual zoom never asks
// the server to render or selects a different physical level on its first notch.
const NATIVE_MIN=-5,NATIVE_MAX=3,DISPLAY_MAX=4,TILE=512;
const map=L.map('map',{crs:L.CRS.Simple,minZoom:NATIVE_MIN,maxZoom:DISPLAY_MAX,zoomSnap:.5,zoomDelta:.5,zoomAnimation:false,fadeAnimation:false,scrollWheelZoom:false,attributionControl:false}).setView([0,0],0);
const views=new Map(),markers=new Map();let dim='overworld',latest=null,initial=true,busy=false,hover=null,lastHover='',biomeBusy=false,needsUpdate=false;
const status=document.getElementById('status'),light=document.getElementById('light');

// 0054: only presentation preferences; no request changes terrain storage.
const dimensionIds=['overworld','the_nether','the_end'];
let enabledDimensions=[true,true,true],statsOverride=null,statsDefault=null;
const drawer=document.getElementById('drawer'),drawerTab=document.getElementById('drawer-tab'),statsCheck=document.getElementById('show-stats');
function showStats(value){statsCheck.checked=value;document.getElementById('stats-section').hidden=!value;for(const b of document.querySelectorAll('[data-dim] span'))b.hidden=!value;}
statsCheck.onchange=()=>{statsOverride=statsCheck.checked;showStats(statsOverride);};
const pinCheck=document.getElementById('pin-drawer');
try{pinCheck.checked=localStorage.getItem('minedmap.pin-drawer')==='1';}catch(e){}
function syncDrawer(){drawer.classList.toggle('pinned',pinCheck.checked);drawerTab.setAttribute('aria-expanded',String(pinCheck.checked||drawer.classList.contains('open')||drawer.matches(':hover')));}
pinCheck.onchange=()=>{try{localStorage.setItem('minedmap.pin-drawer',pinCheck.checked?'1':'0');}catch(e){}syncDrawer();};
drawerTab.onclick=()=>{if(!pinCheck.checked)drawer.classList.toggle('open');syncDrawer();};
drawer.onmouseenter=syncDrawer;
drawer.onmouseleave=()=>{drawer.classList.remove('open');if(drawer.contains(document.activeElement))document.activeElement.blur();syncDrawer();};
syncDrawer();

// 0056: debug shows the real tile canvases. The display is zoomed out by
// CSS only; physical tile level, world center and native-pixel math are unchanged.
const debugCheck=document.getElementById('prediction-debug'),debugOption=document.getElementById('prediction-debug-option');
const debugFrame=document.getElementById('prediction-frame'),debugHUD=document.getElementById('prediction-hud');
let debugOn=false,debugPress=false,debugAllowed=false;
const DEBUG_INSET=.30;
function insideFrame(x,y,r){return x>=r.left&&x<r.right&&y>=r.top&&y<r.bottom;}
function debugPointer(e){const p=e.touches?.[0]||e.changedTouches?.[0]||e;return Number.isFinite(p.clientX)&&Number.isFinite(p.clientY)?p:null;}
function stopDebugGrab(){debugPress=false;const d=map.dragging?._draggable;if(d&&(motion.active||d._moving||d._moved||L.Draggable._dragging===d))d.finishDrag(true);if(motion.active)endPrediction();}
function setPredictionDebug(value){
 value=Boolean(value&&debugAllowed);debugCheck.checked=value;if(debugOn===value)return;
 if(debugOn&&debugPress)stopDebugGrab();else if(motion.active)endPrediction();
 debugOn=value;debugPress=false;const center=map.getCenter(),zoom=map.getZoom();
 document.querySelector('main').classList.toggle('prediction-debug',value);debugFrame.hidden=!value;debugHUD.hidden=!value;document.getElementById('prediction-overview').hidden=!value;
 map.invalidateSize({pan:false,animate:false});map.setView(center,zoom,{animate:false});
 terrain.syncPrediction();update();
}
debugCheck.onchange=()=>setPredictionDebug(debugCheck.checked);
function debugStart(e){if(!debugOn)return;const p=debugPointer(e);if(!p)return;if(e.type==='mousedown'&&e.button!==0)return;
 if(!insideFrame(p.clientX,p.clientY,debugFrame.getBoundingClientRect())){debugPress=false;e.preventDefault();e.stopImmediatePropagation();return;}debugPress=true;
}
function debugMove(e){if(!debugOn||(!debugPress&&!motion.active))return;const p=debugPointer(e);if(p&&!insideFrame(p.clientX,p.clientY,debugFrame.getBoundingClientRect())){stopDebugGrab();if(e.cancelable)e.preventDefault();e.stopImmediatePropagation();}}
for(const type of ['mousedown','touchstart'])map.getContainer().addEventListener(type,debugStart,{capture:true,passive:false});
for(const type of ['mousemove','touchmove','pointermove'])document.addEventListener(type,debugMove,{capture:true,passive:false});
for(const type of ['mouseup','touchend','touchcancel','pointercancel'])document.addEventListener(type,()=>{debugPress=false;},true);
window.addEventListener('blur',()=>{if(debugOn&&(debugPress||motion.active))stopDebugGrab();});
function markDebugCell(layer,item){
 const rank=layer.rank(item.c),role=['visible','margin','outer','predicted','unused'][rank];
 const state=item.pending!==null?'loading':item.version!==null||item.fallback?'ready':'waiting';
 for(const el of [item.canvas,item.wrapper])if(el){if(!debugOn){delete el.dataset.prefetch;delete el.dataset.load;continue;}el.dataset.prefetch=role;el.dataset.load=state;el.dataset.level=String(4-item.c.z);}
 if(debugOn)scheduleDebugPaint(layer);
}
let debugPaintFrame=null;
function scheduleDebugPaint(layer){if(!debugOn||debugPaintFrame!==null)return;debugPaintFrame=requestAnimationFrame(()=>{debugPaintFrame=null;if(debugOn&&terrain===layer)paintPredictionDebug(layer);});}
function paintPredictionDebug(layer){if(!debugOn)return;
 const counts=[0,0,0,0],ready=[0,0,0,0],loading=[0,0,0,0],items=[];
 for(const item of layer.cells.values()){
  const r=layer.rank(item.c);if(r>=4)continue;counts[r]++;if(item.version!==null||item.fallback)ready[r]++;if(item.pending!==null)loading[r]++;items.push({item,r});
 }
 const z=layer._tileZoom,h=predictionHorizon(),[dx,dy]=lodMotion(z),levels=lodLevels(z).map(v=>4-v);
 const f=n=>Math.round(n),direction=Math.hypot(dx,dy)>0?Math.round((Math.atan2(dx,-dy)*180/Math.PI+360)%360)+'°':'—';
 const line=(i,name)=>`${name} Z${levels[i]}: ${ready[i]}/${counts[i]} ready · ${loading[i]} loading`;
 debugHUD.textContent=`PREDICTION DEBUG\nGrab: ${motion.active?'ACTIVE':'idle'}\nSpeed X/Z: ${f(motion.vx)} / ${f(motion.vy)} px/s\nAccel X/Z: ${f(motion.ax)} / ${f(motion.ay)} px/s²\nHorizon: ${f(h*1000)} ms · latency: ${f(latencyMs)} ms\nDirection: ${direction} · offset: ${(Math.hypot(dx,dy)/TILE).toFixed(2)} Z${levels[3]} tiles\n${line(0,'Visible')}\n${line(1,'Ring 1')}\n${line(2,'Ring 2')}\n${line(3,'Predicted')}\nI/O: ${active}/8 · speculative: ${activePredicted}/2\nWhite / blue / violet / yellow`;
 // A fitted overview of actual canvases, not generated test imagery. This shows
 // even the large Z(n+3) footprints that extend outside the debug map itself.
 const overview=document.getElementById('prediction-overview'),ctx=overview.getContext('2d');
 const w=overview.width,hg=overview.height;ctx.clearRect(0,0,w,hg);ctx.fillStyle='#252525';ctx.fillRect(0,0,w,hg);ctx.imageSmoothingEnabled=false;
 if(!items.length||!Number.isInteger(z))return;
 const footprints=items.map(({item,r})=>{const s=2**(z-item.c.z);return {item,r,x:item.c.x*s,y:item.c.y*s,s};});
 const minX=Math.min(...footprints.map(p=>p.x)),minY=Math.min(...footprints.map(p=>p.y)),maxX=Math.max(...footprints.map(p=>p.x+p.s)),maxY=Math.max(...footprints.map(p=>p.y+p.s));
 const scale=Math.min((w-16)/(maxX-minX),(hg-16)/(maxY-minY)),ox=(w-(maxX-minX)*scale)/2,oy=(hg-(maxY-minY)*scale)/2;
 const colors=['#fff','#60a5fa','#c084fc','#facc15'];
 footprints.sort((a,b)=>a.item.c.z-b.item.c.z||b.r-a.r);
 for(const p of footprints){const x=ox+(p.x-minX)*scale,y=oy+(p.y-minY)*scale,s=p.s*scale;if(p.item.version!==null||p.item.fallback)ctx.drawImage(p.item.canvas,x,y,s,s);}
 for(const p of footprints){const x=ox+(p.x-minX)*scale,y=oy+(p.y-minY)*scale,s=p.s*scale;ctx.strokeStyle=colors[p.r];ctx.lineWidth=1.5;ctx.setLineDash(p.item.pending!==null?[4,3]:p.item.version!==null||p.item.fallback?[]:[1,3]);ctx.strokeRect(x+.5,y+.5,Math.max(0,s-1),Math.max(0,s-1));if(s>=22){ctx.fillStyle='#111c';ctx.fillRect(x+2,y+2,22,12);ctx.fillStyle=colors[p.r];ctx.font='10px monospace';ctx.fillText('Z'+(4-p.item.c.z),x+4,y+12);}}
 ctx.setLineDash([]);
 // The three geographic zone boundaries are drawn in addition to tile borders.
 const plan=lodPlan(layer.viewport(),z,dx,dy);
 for(let i=2;i>=0;i--){const r=plan.ranges[i],f=2**(z-plan.levels[i]);const x=ox+(r.min.x*f-minX)*scale,y=oy+(r.min.y*f-minY)*scale;ctx.strokeStyle=colors[i];ctx.lineWidth=2;ctx.strokeRect(x,y,(r.max.x-r.min.x+1)*f*scale,(r.max.y-r.min.y+1)*f*scale);}
}

function applyInterface(v){if(!v)return;
 debugAllowed=v.show_prediction_debug===true;debugOption.hidden=!debugAllowed;if(!debugAllowed&&debugOn)setPredictionDebug(false);
 enabledDimensions=v.show_dimensions.map(Boolean);const any=enabledDimensions.some(Boolean);
 for(const b of document.querySelectorAll('[data-dim]'))b.hidden=!enabledDimensions[dimensionIds.indexOf(b.dataset.dim)];
 document.getElementById('no-dimensions').hidden=any;
 if(any&&!enabledDimensions[dimensionIds.indexOf(dim)])select(dimensionIds[enabledDimensions.indexOf(true)]);
 if(!any){endPrediction();for(const item of terrain.cells.values())cancel(item);}
 if(statsDefault!==v.show_stats){statsDefault=v.show_stats;statsOverride=null;}showStats(statsOverride??statsDefault);
 document.getElementById('coords').hidden=!v.show_coordinates;document.getElementById('biome').hidden=!v.show_biome;
 drawer.style.setProperty('--panel-opacity',String(v.panel_opacity/100));
 const overlay=document.getElementById('map-overlay');overlay.style.color=v.text_color;overlay.style.fontSize=v.text_size+'px';
}

async function json(path){const r=await fetch(path,{cache:'no-store'});if(!r.ok)throw Error(r.status);return r.json();}
function nativeZoom(z,previous){const c=Math.max(NATIVE_MIN,Math.min(NATIVE_MAX,z));if(Number.isInteger(c))return c;if(Number.isInteger(previous)&&Math.abs(previous-c)<=.500001)return previous;return Math.floor(c);}
// Standard mouse: one discrete half-step per wheel event. Small trackpad events accumulate.
let wheel=0;map.getContainer().addEventListener('wheel',e=>{e.preventDefault();const dy=e.deltaMode===1?e.deltaY*40:e.deltaMode===2?e.deltaY*800:e.deltaY;if(!dy)return;if(Math.sign(wheel)!==Math.sign(dy))wheel=0;wheel+=dy;if(Math.abs(wheel)<40)return;const direction=Math.sign(wheel);wheel=0;const next=Math.max(NATIVE_MIN,Math.min(DISPLAY_MAX,map.getZoom()-direction*.5));if(next!==map.getZoom()){const r=map.getContainer().getBoundingClientRect();map.setZoomAround(L.point(e.clientX-r.left,e.clientY-r.top),next,{animate:false});}},{passive:false});
function forgetDimension(d){}
// 0050: only a synchronous snapshot of visible old pixels, not a tile cache.
function transitionRect(old,c){const ratio=2**(c.z-old.z);const x=(old.x*ratio-c.x)*TILE,y=(old.y*ratio-c.y)*TILE,w=TILE*ratio;const l=Math.max(0,x),t=Math.max(0,y),r=Math.min(TILE,x+w),b=Math.min(TILE,y+w);return r>l&&b>t?[(l-x)/ratio,(t-y)/ratio,(r-l)/ratio,(b-t)/ratio,l,t,r-l,b-t]:null;}
function paintTransition(sources,c,canvas){const ctx=canvas.getContext('2d');ctx.imageSmoothingEnabled=false;let painted=false;for(const old of sources){const rect=transitionRect(old.c,c);if(rect){ctx.drawImage(old.canvas,...rect);painted=true;}}return painted;}
function captureTransition(layer,center){const range=layer._pxBoundsToTileRange(layer._getTiledPixelBounds(center));const sources=[];for(const item of layer.cells.values()){if(!item.attached||item.c.z!==layer._tileZoom||!range.contains(L.point(item.c.x,item.c.y))||(!item.version&&!item.fallback)||!item.canvas.width)continue;const canvas=document.createElement('canvas');canvas.width=canvas.height=TILE;canvas.getContext('2d').drawImage(item.canvas,0,0);sources.push({c:item.c,canvas});}return sources;}
function releaseTransition(sources){for(const item of sources){item.canvas.width=0;item.canvas.height=0;}}

// 0049: visible canvases own their pixels; no decoded bitmap cache.
let z1Worker=null,z1Init=null,z1Seq=0;const z1Waiting=new Map();
function workerCall(data){return new Promise((resolve,reject)=>{const id=++z1Seq;const timer=setTimeout(()=>{z1Waiting.delete(id);reject(Error('worker timeout'));},15000);z1Waiting.set(id,{resolve,reject,timer});z1Worker.postMessage({...data,id},[data.bytes]);});}
async function initZ1(){if(!z1Init){z1Init=(async()=>{z1Worker=new Worker('/z1-worker.js');z1Worker.onmessage=e=>{const p=z1Waiting.get(e.data.id);if(!p)return;z1Waiting.delete(e.data.id);clearTimeout(p.timer);e.data.error?p.reject(Error(e.data.error)):p.resolve(e.data.result);};const r=await fetch('/z1-atlas.bin',{cache:'no-store'});if(!r.ok)throw Error(r.status);await workerCall({init:true,bytes:await r.arrayBuffer()});})().catch(e=>{z1Worker?.terminate();z1Worker=null;z1Init=null;throw e;});}return z1Init;}
function parseTile(url){const u=new URL(url,location.origin);const m=u.pathname.match(/^\/zoom-tile\/([^/]+)\/(\d+)\/(-?\d+)\/(-?\d+)\/([^/]+)$/);if(!m)return null;return {dim:m[1],level:Number(m[2]),x:Number(m[3]),z:Number(m[4]),kind:m[5],key:u.pathname+u.search};}
async function z1Bitmap(url,signal){await initZ1();const response=await fetch(url,{signal,cache:'no-store'});if(!response.ok)throw Error(response.status);const raw=await workerCall({bytes:await response.arrayBuffer()});if(signal.aborted)throw Error('obsolete');const bitmap=await createImageBitmap(new ImageData(new Uint8ClampedArray(raw),512,512));return bitmap;}
async function composeLevel(parsed,signal){const factor=1<<(parsed.level-1);const canvas=(typeof OffscreenCanvas!=='undefined')?new OffscreenCanvas(512,512):Object.assign(document.createElement('canvas'),{width:512,height:512});canvas.width=512;canvas.height=512;const ctx=canvas.getContext('2d',{alpha:true});ctx.imageSmoothingEnabled=false;ctx.clearRect(0,0,512,512);const childSize=512/factor;for(let dz=0;dz<factor;dz++)for(let dx=0;dx<factor;dx++){const cx=parsed.x*factor+dx,cz=parsed.z*factor+dz;const child=`/zoom-tile/${parsed.dim}/1/${cx}/${cz}/blocks.bin`;if(signal.aborted)throw Error("obsolete");try{const bmp=await z1Bitmap(child,signal);try{ctx.drawImage(bmp,dx*childSize,dz*childSize,childSize,childSize);}finally{bmp.close();}}catch(e){if(signal.aborted||e.message!=="404")throw e;}}if(signal.aborted)throw Error('obsolete');const out=await createImageBitmap(canvas);return out;}
async function browserBitmap(url,signal){const parsed=parseTile(url);if(!parsed)throw Error('unparsed tile');if(parsed.level===1&&parsed.kind==='blocks.bin')return z1Bitmap(url,signal);if(parsed.level===2&&parsed.kind==='map.webp')return composeLevel(parsed,signal);const response=await fetch(url,{signal,cache:'no-store'});if(!response.ok)throw Error(response.status);return createImageBitmap(await response.blob());}

// 0055: native-pixel vector prediction. Only a genuine Leaflet drag activates it.
const PREFETCH_MAX_TILES=3,PREFETCH_MAX_CELLS=24,PREFETCH_CONCURRENCY=2;
let motion={active:false,z:null,last:null,at:0,vx:0,vy:0,ax:0,ay:0},latencyMs=400;
function predictOffset(vx,vy,ax,ay,h){
 const speed=Math.hypot(vx,vy);if(speed<8)return [0,0];
 const an=Math.hypot(ax,ay),amax=TILE*12;if(an>amax){ax*=amax/an;ay*=amax/an;}
 let dx=vx*h+.5*ax*h*h,dy=vy*h+.5*ay*h*h;
 if(dx*vx+dy*vy<=0){dx=vx*h;dy=vy*h;}
 const n=Math.hypot(dx,dy);if(!n)return [0,0];
 const distance=Math.min(PREFETCH_MAX_TILES*TILE,Math.max(TILE,n));return [dx*distance/n,dy*distance/n];
}
function predictedCells(range,dx,dy){
 if(!dx&&!dy)return [];
 const limit=PREFETCH_MAX_TILES*TILE,n=Math.hypot(dx,dy);if(n>limit){dx*=limit/n;dy*=limit/n;}
 const min=range.min,max=range.max,found=new Map(),steps=Math.max(1,Math.ceil(Math.hypot(dx,dy)/TILE*2));
 for(let i=1;i<=steps;i++){
  const sx=dx*i/(steps*TILE),sy=dy*i/(steps*TILE);
  for(let y=min.y+Math.floor(sy);y<=max.y+Math.ceil(sy);y++)for(let x=min.x+Math.floor(sx);x<=max.x+Math.ceil(sx);x++){
   if(x>=min.x&&x<=max.x&&y>=min.y&&y<=max.y)continue;
   const k=x+'/'+y;if(!found.has(k))found.set(k,{x,y,step:i,dist:Math.hypot(Math.max(min.x-x,0,x-max.x),Math.max(min.y-y,0,y-max.y))});
  }
 }
 return [...found.values()].sort((a,b)=>a.step-b.step||a.dist-b.dist||a.y-b.y||a.x-b.x).slice(0,PREFETCH_MAX_CELLS);
}

function containsCell(range,c){return c.x>=range.min.x&&c.x<=range.max.x&&c.y>=range.min.y&&c.y<=range.max.y;}
function expandRange(range,n){return {min:{x:range.min.x-n,y:range.min.y-n},max:{x:range.max.x+n,y:range.max.y+n}};}
function shrinkPixelRange(range,inset){const x=(range.max.x-range.min.x)*inset,y=(range.max.y-range.min.y)*inset;return {min:{x:range.min.x+x,y:range.min.y+y},max:{x:range.max.x-x,y:range.max.y-y}};}
function warmCells(range){const outer=expandRange(range,1),out=[];for(let y=outer.min.y;y<=outer.max.y;y++)for(let x=outer.min.x;x<=outer.max.x;x++)if(!containsCell(range,{x,y}))out.push({x,y});return out;}
function predictionHorizon(){return Math.min(.9,Math.max(.25,(latencyMs+100)/1000));}


// 0057: all ranges use inclusive tile coordinates at their own physical zoom.
function lodKey(c){return `${c.z}/${c.x}/${c.y}`;}
function projectRange(r,fromZ,toZ){
 const f=2**(fromZ-toZ);
 return {min:{x:Math.floor(r.min.x/f),y:Math.floor(r.min.y/f)},max:{x:Math.ceil((r.max.x+1)/f)-1,y:Math.ceil((r.max.y+1)/f)-1}};
}
function coversCell(inner,innerZ,c){
 const f=2**(innerZ-c.z);
 return c.x*f>=inner.min.x&&c.y*f>=inner.min.y&&(c.x+1)*f<=inner.max.x+1&&(c.y+1)*f<=inner.max.y+1;
}
function lodLevels(z){return [z,Math.max(NATIVE_MIN,z-1),Math.max(NATIVE_MIN,z-2),Math.max(NATIVE_MIN,z-3)];}
function lodPlan(range,z,dx=0,dy=0){
 const [,z1,z2,z3]=lodLevels(z),r1=expandRange(projectRange(range,z,z1),1),r2=expandRange(projectRange(r1,z1,z2),1),r3=projectRange(r2,z2,z3);
 const cells=new Map();
 const add=(c,rank)=>{if(c.z===z&&containsCell(range,c))return;const key=lodKey(c);if(!cells.has(key))cells.set(key,{...c,rank});};
 const ring=(outer,outerZ,inner,innerZ,rank)=>{
  for(let y=outer.min.y;y<=outer.max.y;y++)for(let x=outer.min.x;x<=outer.max.x;x++){
   const c={x,y,z:outerZ};if(!coversCell(inner,innerZ,c))add(c,rank);
  }
 };
 ring(r1,z1,range,z,1);ring(r2,z2,r1,z1,2);
 if(dx||dy){
  // Include coarse boundary parents that extend past ring 2 in the direction
  // of motion. Then add the swept exterior, never farther than three Z(n+3) tiles.
  const f=2**(z2-z3),edge=[];
  for(let y=r3.min.y;y<=r3.max.y;y++)for(let x=r3.min.x;x<=r3.max.x;x++){
   const c={x,y,z:z3};if(coversCell(r2,z2,c))continue;
   if((dx>0&&(x+1)*f>r2.max.x+1)||(dx<0&&x*f<r2.min.x)||(dy>0&&(y+1)*f>r2.max.y+1)||(dy<0&&y*f<r2.min.y))edge.push(c);
  }
  let n=0;
  for(const p of [...edge,...predictedCells(r3,dx,dy)]){
   const c={x:p.x,y:p.y,z:z3},k=lodKey(c);if(cells.has(k)||coversCell(r2,z2,c))continue;
   add(c,3);if(++n>=PREFETCH_MAX_CELLS)break;
  }
 }
 return {cells,levels:[z,z1,z2,z3],ranges:[range,r1,r2,r3]};
}
function lodMotion(z){const pz=lodLevels(z)[3],f=2**(z-pz);return motion.active&&motion.z===z?predictOffset(motion.vx/f,motion.vy/f,motion.ax/f,motion.ay/f,predictionHorizon()):[0,0];}

function beginPrediction(){if(debugOn&&!debugPress)return;const z=terrain._tileZoom;motion={active:Number.isInteger(z),z,last:map.project(map.getCenter(),z),at:performance.now(),vx:0,vy:0,ax:0,ay:0};}
function samplePrediction(){
 if(!motion.active||motion.z!==terrain._tileZoom)return;
 const now=performance.now(),dt=(now-motion.at)/1000;if(dt<.05)return;
 const p=map.project(map.getCenter(),motion.z),vx=(p.x-motion.last.x)/dt,vy=(p.y-motion.last.y)/dt;
 if(dt>.5){motion.vx=0;motion.vy=0;motion.ax=0;motion.ay=0;}
 const reversal=motion.vx*vx+motion.vy*vy<0;
 const nx=reversal?vx:.55*vx+.45*motion.vx,ny=reversal?vy:.55*vy+.45*motion.vy;
 motion.ax=reversal?0:.3*(nx-motion.vx)/dt+.7*motion.ax;motion.ay=reversal?0:.3*(ny-motion.vy)/dt+.7*motion.ay;
 motion.vx=nx;motion.vy=ny;motion.last=p;motion.at=now;terrain.syncPrediction();
}
function endPrediction(){motion.active=false;debugPress=false;motion.vx=motion.vy=motion.ax=motion.ay=0;terrain.syncPrediction();}

// 0056: one shared queue. Visible > permanent one-tile ring > grab prediction.
// Both offscreen classes share the two speculative slots; at most eight I/O jobs.
const jobs=[];let active=0,activePredicted=0;
function pump(){
 for(let i=jobs.length-1;i>=0;i--)if(jobs[i].signal.aborted||jobs[i].priority()>3){const [j]=jobs.splice(i,1);j.reject(Error('obsolete'));}
 while(active<8&&jobs.length){
  let i=jobs.findIndex(j=>j.priority()===0);if(i<0){if(activePredicted>=PREFETCH_CONCURRENCY)return;i=jobs.findIndex(j=>j.priority()===1);if(i<0)i=jobs.findIndex(j=>j.priority()===2);if(i<0)i=jobs.findIndex(j=>j.priority()===3);if(i<0)return;}
  const [j]=jobs.splice(i,1),pred=j.priority()>0;active++;if(pred)activePredicted++;
  const controller=new AbortController(),abort=()=>controller.abort(),start=performance.now();
  j.signal.addEventListener('abort',abort,{once:true});const timer=setTimeout(abort,20000);
  Promise.resolve().then(()=>j.run(controller.signal)).then(result=>{
   if(controller.signal.aborted){result?.close?.();j.reject(Error('obsolete'));return;}
   latencyMs=.85*latencyMs+.15*Math.min(2000,performance.now()-start);j.resolve(result);
  },j.reject).finally(()=>{clearTimeout(timer);j.signal.removeEventListener('abort',abort);active--;if(pred)activePredicted--;pump();});
 }
}
function queueIO(run,signal,priority){return new Promise((resolve,reject)=>{jobs.push({run,signal,priority,resolve,reject});pump();});}
function fetchTile(url,signal,priority){return queueIO(s=>browserBitmap(url,s),signal,priority);}
function fetchChildren(url,signal,priority){return queueIO(async s=>{const r=await fetch(url,{signal:s,cache:'no-store'});if(!r.ok)throw Error(r.status);return (await r.json()).children;},signal,priority);}
function cancel(item){item.controller?.abort();item.controller=null;item.pending=null;}
function clearCell(item){cancel(item);item.canvas.getContext('2d').clearRect(0,0,TILE,TILE);item.version=null;item.fallback=false;item.fallbackKey=null;item.nativeVersion=null;item.rootOpaque=false;item.provisional=false;item.nativeOnly=false;item.seedSignature=null;item.lit=null;item.paintId++;}
let refillTimer=null;
function schedulePrefetchRefill(){if(refillTimer!==null)return;refillTimer=setTimeout(()=>{refillTimer=null;update();},100);}

// 0055: breadth-first sparse recursion. A published tile is not a full mask.
function fallbackRect(level,c,childLevel,x,z){const factor=2**(level-childLevel),side=TILE/factor;return [(x-c.x*factor)*side,(z-c.y*factor)*side,side,side];}
function hasAlphaHole(data){for(let i=3;i<data.length;i+=4)if(data[i]===0)return true;return false;}
async function walkFallback(root,{hasHole,draw,children,valid}){
 const nodes=[root];let complete=true,rootOpaque=false;
 for(let i=0;i<nodes.length;i++){
  if(!valid())throw Error('obsolete');const n=nodes[i];if(!hasHole(n))continue;
  if(n[3]!=null){try{await draw(n);}catch(e){if(!valid())throw e;complete=false;}}
  if(!valid())throw Error('obsolete');const holes=hasHole(n);if(i===0)rootOpaque=!holes&&n[3]!=null;
  if(holes&&n[0]>1){try{const next=await children(n);nodes.push(...next);}catch(e){if(!valid())throw e;complete=false;}}
 }
 return {complete,rootOpaque};
}
function requestCell(layer,item,d,lit,revision,subtree){
 const {c,canvas}=item,level=4-c.z,version=`${subtree}/${lit}`,nativeVersion=`${revision}/${lit}`;
 if(item.pending!==null)return;if(item.version===version&&(!item.nativeOnly||!layer.isVisible(c)))return;
 if(!layer.isVisible(c)&&item.version!==null&&item.nativeVersion===nativeVersion){item.version=version;return;}
 if(item.rootOpaque&&item.nativeVersion===nativeVersion){item.version=version;return;}
 const controller=new AbortController(),signal=controller.signal;item.controller=controller;item.pending=version;
 const valid=()=>!signal.aborted&&terrain===layer&&dim===d&&light.checked===lit&&layer.cells.get(layer.key(c))===item&&item.controller===controller&&layer.isWanted(c);
 const priority=()=>!valid()?4:layer.isVisible(c)?0:layer.rank(c);
 (async()=>{let scratch=null,source=null,deferredChildren=false;try{
  scratch=document.createElement('canvas');scratch.width=scratch.height=TILE;
  const ctx=scratch.getContext('2d',{willReadFrequently:true});ctx.imageSmoothingEnabled=false;
  if(lit){source=document.createElement('canvas');source.width=source.height=TILE;}
  const rect=n=>fallbackRect(level,c,n[0],n[1],n[2]);
  const result=await walkFallback([level,c.x,c.y,revision],{
   valid,hasHole:n=>hasAlphaHole(ctx.getImageData(...rect(n)).data),
   children:([l,x,z])=>{if(!layer.isVisible(c)){deferredChildren=true;return Promise.resolve([]);}return fetchChildren(`/zoom-fallback/${d}/${l}/${x}/${z}/children.json`,signal,priority);},
   draw:async n=>{const [l,x,z,rev]=n,base=`/zoom-tile/${d}/${l}/${x}/${z}`,r=rect(n);let a=null,b=null;
    try{
     a=await fetchTile(`${base}/${l===1?'blocks.bin':'map.webp'}?v=0057-${rev}`,signal,priority);
     if(lit)b=await fetchTile(`${base}/light.webp?v=0057-${rev}`,signal,priority);
     if(!valid())throw Error('obsolete');let img=a;
     // A light overlay may not turn a missing terrain pixel into opaque coverage.
     if(b){const sc=source.getContext('2d');sc.imageSmoothingEnabled=false;sc.globalCompositeOperation='source-over';sc.globalAlpha=1;sc.clearRect(0,0,TILE,TILE);sc.drawImage(a,0,0,TILE,TILE);sc.globalCompositeOperation='source-atop';sc.globalAlpha=.75;sc.drawImage(b,0,0,TILE,TILE);sc.globalAlpha=1;sc.globalCompositeOperation='source-over';img=source;}
     // Coarser/target pixels already painted win; descendants only fill gaps.
     ctx.globalCompositeOperation='destination-over';ctx.drawImage(img,...r);ctx.globalCompositeOperation='source-over';
     const dest=canvas.getContext('2d');dest.imageSmoothingEnabled=false;dest.drawImage(scratch,...r,...r);item.fallback=true;item.lit=lit;item.paintId++;markDebugCell(layer,item);
    }finally{a?.close();b?.close();}
   }
  });
  if(valid()&&result.complete){const dest=canvas.getContext('2d');if(!item.provisional||result.rootOpaque)dest.clearRect(0,0,TILE,TILE);dest.drawImage(scratch,0,0);item.version=version;item.nativeVersion=nativeVersion;item.rootOpaque=result.rootOpaque;item.fallback=!result.rootOpaque;item.provisional=item.provisional&&!result.rootOpaque;item.nativeOnly=deferredChildren;item.lit=lit;item.paintId++;if(!layer.isVisible(c))schedulePrefetchRefill();}
 }catch(e){}finally{if(scratch){scratch.width=0;scratch.height=0;}if(source){source.width=0;source.height=0;}if(item.controller===controller){item.pending=null;item.controller=null;markDebugCell(layer,item);}}})();
}
const dimensionCounts=new Map();
const Terrain=L.GridLayer.extend({
 initialize(options){
  L.GridLayer.prototype.initialize.call(this,options);this.cells=new Map();this.lodWanted=new Map();this.disposing=false;
  this.prefetchPane=map.getPane('minedmap-prefetch')||map.createPane('minedmap-prefetch');this.prefetchPane.style.zIndex='190';this.prefetchPane.style.pointerEvents='none';
  this.on('tileunload',e=>{const k=this.key(e.coords),item=this.cells.get(k);if(item?.canvas!==e.tile)return;item.attached=false;
   if(!this.disposing&&this.isWanted(item.c)){this.positionCell(item);return;}this.releaseCell(item);this.cells.delete(k);
  });
 },
 releaseCell(item){cancel(item);item.wrapper?.remove();item.wrapper=null;item.canvas.width=0;item.canvas.height=0;},
 onRemove(m){this.disposing=true;try{L.GridLayer.prototype.onRemove.call(this,m);}finally{for(const item of this.cells.values())this.releaseCell(item);this.cells.clear();this.lodWanted.clear();}},
 getEvents(){const e=L.GridLayer.prototype.getEvents.call(this);delete e.viewprereset;return e;},
 // Keep virtual half-step grid and transition snapshots; physical Z stays fixed.
 _setView(center,zoom,noPrune,noUpdate){const z=nativeZoom(zoom,this._tileZoom);const sources=Number.isInteger(this._tileZoom)&&z!==this._tileZoom?captureTransition(this,center):[];this.transition=sources;try{L.GridLayer.prototype._setView.call(this,center,z,noPrune,noUpdate);this._setZoomTransforms(center,zoom);if(sources.length){for(const item of this.cells.values()){if(item.c.z===z&&item.attached&&!item.version&&!item.fallback)item.fallback=paintTransition(sources,item.c,item.canvas);}}}finally{this.transition=null;releaseTransition(sources);}},
 key(c){return lodKey(c);},
 viewport(){const bounds=this._getTiledPixelBounds(map.getCenter());if(!debugOn)return this._pxBoundsToTileRange(bounds);const r=shrinkPixelRange(bounds,DEBUG_INSET);return this._pxBoundsToTileRange(L.bounds(L.point(r.min.x,r.min.y),L.point(r.max.x,r.max.y)));},
 isVisible(c){return c.z===this._tileZoom&&containsCell(this.viewport(),c);},
 rank(c){if(this.disposing||!enabledDimensions.some(Boolean))return 4;if(this.isVisible(c))return 0;return this.lodWanted.get(this.key(c))?.rank??4;},
 isWanted(c){return this.rank(c)<4;},
 // Coarse canvases live in a real, noninteractive pane below Leaflet's native tile pane.
 // Their geographic footprint, including negative coords and fractional zooms, is exact.
 positionCell(item){
  if(item.attached||this.disposing)return;
  if(!item.wrapper){const el=document.createElement('div');el.className='lod-tile';el.append(item.canvas);this.prefetchPane.append(el);item.wrapper=el;}
  const {c}=item,scale=map.getZoomScale(map.getZoom(),c.z),p=L.point(c.x*TILE*scale,c.y*TILE*scale).subtract(map.getPixelOrigin()),side=TILE*scale;
  L.DomUtil.setPosition(item.wrapper,p);item.wrapper.style.width=side+'px';item.wrapper.style.height=side+'px';item.wrapper.style.zIndex=String(c.z-NATIVE_MIN+1);markDebugCell(this,item);
 },
 // Reuse already painted coarser pixels, never fetch a lower-detail intermediate
 // just because a cell became visible. Native requests always start at Zn.
 seedCell(item){
  if(item.rootOpaque||!this.isVisible(item.c))return;
  const sources=[];for(const old of this.cells.values())if(old!==item&&old.c.z<item.c.z&&old.lit===light.checked&&(old.version!==null||old.fallback)&&old.canvas.width){const rect=transitionRect(old.c,item.c);if(rect)sources.push({old,rect});}
  if(!sources.length)return;
  sources.sort((a,b)=>b.old.c.z-a.old.c.z);const signature=sources.map(({old})=>`${this.key(old.c)}:${old.paintId}`).join('|');if(item.seedSignature===signature)return;
  const ctx=item.canvas.getContext('2d');ctx.imageSmoothingEnabled=false;ctx.globalCompositeOperation='destination-over';
  try{for(const {old,rect} of sources)ctx.drawImage(old.canvas,...rect);}finally{ctx.globalCompositeOperation='source-over';}
  item.seedSignature=signature;item.provisional=true;item.fallback=true;item.lit=light.checked;item.paintId++;
 },
 makeCell(c,attached){const canvas=document.createElement('canvas');canvas.width=canvas.height=TILE;canvas.style.imageRendering='pixelated';const fallback=attached&&paintTransition(this.transition||[],c,canvas);const item={canvas,c,attached,wrapper:null,version:null,nativeVersion:null,rootOpaque:false,pending:null,controller:null,fallback,fallbackKey:null,provisional:false,nativeOnly:false,seedSignature:null,paintId:0,lit:fallback?light.checked:null};this.cells.set(this.key(c),item);if(attached)this.seedCell(item);return item;},
 createTile(c){const old=this.cells.get(this.key(c));if(old&&!old.attached){old.wrapper?.remove();old.wrapper=null;old.attached=true;old.c=c;this.seedCell(old);return old.canvas;}if(old)this.releaseCell(old);return this.makeCell(c,true).canvas;},
 syncPrediction(){
  const z=this._tileZoom;if(!Number.isInteger(z)||this.disposing)return;
  const [dx,dy]=lodMotion(z),view=this.viewport(),plan=lodPlan(view,z,dx,dy),enabled=enabledDimensions.some(Boolean);this.lodWanted=enabled?plan.cells:new Map();
  // Leaflet's grid update can lag behind drag events. Create the newly visible
  // native cells first, so an outgoing coarse tile is not discarded before its
  // pixels have been handed off. Leaflet subsequently attaches the same canvas.
  if(enabled)for(let y=view.min.y;y<=view.max.y;y++)for(let x=view.min.x;x<=view.max.x;x++){
   const c=L.extend(L.point(x,y),{z});if(!this.cells.has(this.key(c)))this.makeCell(c,false);
  }
  // Seed the visible target before retiring previous coarse/predicted sources.
  // They may no longer be in the new plan, but their pixels are already useful.
  if(enabled)for(const item of this.cells.values())if(this.isVisible(item.c))this.seedCell(item);
  for(const c of this.lodWanted.values())if(!this.cells.has(this.key(c)))this.makeCell(L.extend(L.point(c.x,c.y),{z:c.z}),false);
  for(const [k,item] of this.cells){
   if(this.isWanted(item.c)){if(!item.attached)this.positionCell(item);markDebugCell(this,item);continue;}
   if(!item.attached){this.releaseCell(item);this.cells.delete(k);}else if(item.pending!==null||item.version!==null||item.fallback)clearCell(item);
   if(item.attached)markDebugCell(this,item);
  }
  pump();scheduleDebugPaint(this);
 },
 async refresh(dimension){
  const z=this._tileZoom;if(!Number.isInteger(z)||this.disposing)return;this.syncPrediction();
  const groups=new Map();for(const item of this.cells.values())if(this.isWanted(item.c)){const l=item.c.z;if(!groups.has(l))groups.set(l,[]);groups.get(l).push(item);}
  // Separate index requests for each physical level. Start native work before
  // waiting on any lower-resolution metadata. All bitmap I/O shares the same cap.
  for(const [physical,cells] of [...groups.entries()].sort((a,b)=>b[0]-a[0])){
   const xs=cells.map(v=>v.c.x),zs=cells.map(v=>v.c.y),level=4-physical;
   const data=await json(`/zoom-index/${dimension}/${level}/${Math.min(...xs)}/${Math.min(...zs)}/${Math.max(...xs)}/${Math.max(...zs)}.json`);
   if(this!==terrain||dimension!==dim||z!==this._tileZoom||this.disposing)return;if(data.limited)continue;
   const coverage=new Map((data.coverage||[]).map(([x,y,token,rev])=>[`${x}/${y}`,{token,rev}])),lit=light.checked;
   const range=projectRange(this.viewport(),z,physical),cx=(range.min.x+range.max.x)/2,cy=(range.min.y+range.max.y)/2,dist=c=>Math.hypot(c.x-cx,c.y-cy);
   cells.sort((a,b)=>this.rank(a.c)-this.rank(b.c)||dist(a.c)-dist(b.c));
   let speculative=[...this.cells.values()].filter(v=>v.pending!==null&&!this.isVisible(v.c)).length;
   for(const item of cells){const {c}=item;if(this.cells.get(this.key(c))!==item||!this.isWanted(c))continue;
    const info=coverage.get(`${c.x}/${c.y}`);if(!info){if(item.pending!==null||item.version!==null||item.fallback&&!item.provisional){clearCell(item);this.seedCell(item);}continue;}
    const pred=!this.isVisible(c);if(pred&&info.rev==null){if(item.pending!==null||item.version!==null||item.fallback)clearCell(item);continue;}
    if(pred&&speculative>=PREFETCH_CONCURRENCY)continue;
    const was=item.pending;requestCell(this,item,dimension,lit,info.rev,info.token);if(pred&&was===null&&item.pending!==null)speculative++;
   }
  }
  scheduleDebugPaint(this);
 }
});
function newLayer(){return new Terrain({tileSize:TILE,maxNativeZoom:NATIVE_MAX,minNativeZoom:NATIVE_MIN,minZoom:NATIVE_MIN,maxZoom:DISPLAY_MAX,keepBuffer:0,updateWhenIdle:false,updateInterval:100,updateWhenZooming:true,noWrap:true}).addTo(map);}
let terrain=newLayer();
function center(){const d=latest?.dimensions?.find(d=>d.id===dim);if(d?.center){map.setView([-d.center[1]*16-8,d.center[0]*16+8],0,{animate:false});return true;}return false;}
function select(next){if(dim===next||!enabledDimensions[dimensionIds.indexOf(next)])return;endPrediction();views.set(dim,[map.getCenter(),map.getZoom()]);for(const item of terrain.cells.values())cancel(item);dim=next;map.removeLayer(terrain);terrain=newLayer();document.querySelectorAll('[data-dim]').forEach(b=>b.classList.toggle('active',b.dataset.dim===dim));const old=views.get(dim);if(old)map.setView(...old);else if(!center())map.setView([0,0],0);initial=!old&&!latest?.dimensions?.find(d=>d.id===dim)?.center;lastHover='';hover=null;document.getElementById('biome').textContent='Biome: —';document.getElementById('footer-dim').textContent=dim;updatePlayers(latest?.players||[]);update();}
document.querySelectorAll('[data-dim]').forEach(b=>b.onclick=()=>select(b.dataset.dim));document.getElementById('center').onclick=()=>center();
function face(skin){const c=document.createElement('canvas');c.width=c.height=8;c.className='player-head';const ctx=c.getContext('2d');ctx.fillStyle='#be906b';ctx.fillRect(0,0,8,8);ctx.fillStyle='#523923';ctx.fillRect(0,0,8,2);ctx.fillStyle='#fff';ctx.fillRect(1,4,2,1);ctx.fillRect(5,4,2,1);ctx.fillStyle='#38507b';ctx.fillRect(2,4,1,1);ctx.fillRect(5,4,1,1);ctx.fillStyle='#784b39';ctx.fillRect(3,6,2,1);if(typeof skin==='string'&&/^https:\/\/textures\.minecraft\.net\/texture\/[0-9a-f]{32,64}$/i.test(skin)){const img=new Image();img.referrerPolicy='no-referrer';img.onload=()=>{if(img.naturalWidth<64||img.naturalHeight<32)return;const s=img.naturalWidth/64;ctx.clearRect(0,0,8,8);ctx.imageSmoothingEnabled=false;ctx.drawImage(img,8*s,8*s,8*s,8*s,0,0,8,8);ctx.drawImage(img,40*s,8*s,8*s,8*s,0,0,8,8);};img.src=skin;}return c;}
function playerIcon(p){const box=document.createElement('div');box.className='player-marker';box.append(face(p.skin));const label=document.createElement('span');label.textContent=p.name;box.append(label);return L.divIcon({html:box,className:'player-icon',iconSize:[24,24],iconAnchor:[12,12]});}
let playerListSignature='';
function updatePlayers(players){const wanted=new Set();for(const p of players){if(p.dimension!==dim)continue;wanted.add(p.name);let m=markers.get(p.name);if(!m){m={marker:L.marker([-p.z,p.x],{icon:playerIcon(p),interactive:false,zIndexOffset:1000}).addTo(map),skin:p.skin};markers.set(p.name,m);}else{m.marker.setLatLng([-p.z,p.x]);if(m.skin!==p.skin){m.marker.setIcon(playerIcon(p));m.skin=p.skin;}}}for(const [name,m] of markers){if(!wanted.has(name)){map.removeLayer(m.marker);markers.delete(name);}}const signature=JSON.stringify([enabledDimensions,players.map(p=>[p.name,p.dimension,p.skin])]);if(signature===playerListSignature)return;playerListSignature=signature;const list=document.getElementById('players');list.replaceChildren();for(const p of players){if(!enabledDimensions[dimensionIds.indexOf(p.dimension)])continue;const b=document.createElement('button');b.className='player-row';b.append(face(p.skin),document.createTextNode(p.name));b.title=p.dimension;b.onclick=()=>{const q=latest?.players?.find(q=>q.name===p.name);if(q){select(q.dimension);map.setView([-q.z,q.x],3);}};list.append(b);}if(!players.length)list.textContent='No players online';}
map.on('mousemove',e=>{const x=Math.floor(e.latlng.lng),z=Math.floor(-e.latlng.lat);hover={x,z,dim};document.getElementById('coords').textContent=`X: ${x} Z: ${z}`;});
map.on('mouseout',()=>{hover=null;lastHover='';document.getElementById('biome').textContent='Biome: —';});
setInterval(async()=>{if(!hover||biomeBusy||latest?.interface?.show_biome===false||!enabledDimensions.some(Boolean))return;const h={...hover},key=`${h.dim}/${h.x}/${h.z}`;if(key===lastHover)return;biomeBusy=true;try{const b=await json(`/biome/${key}.json`);if(hover&&dim===h.dim&&hover.x===h.x&&hover.z===h.z){document.getElementById('biome').textContent='Biome: '+(b.biome||'not mapped');lastHover=b.biome?key:'';}}catch(e){}finally{biomeBusy=false;}},350);
async function update(){if(busy){needsUpdate=true;return;}busy=true;try{const next=await json('/status.json');if(latest?.atlas_id&&next.atlas_id&&latest.atlas_id!==next.atlas_id){location.reload();return;}latest=next;if(latest.ui_version!=='0057')throw Error('Server/UI version mismatch');applyInterface(latest.interface);document.getElementById('world').textContent=latest.world||'Waiting for world';for(const d of latest.dimensions){document.getElementById(d.id+'-count').textContent=d.count;const prev=dimensionCounts.get(d.id);if(latest.cache_ready&&prev>0&&d.count===0){forgetDimension(d.id);if(d.id===dim)for(const item of terrain.cells.values())clearCell(item);}if(latest.cache_ready)dimensionCounts.set(d.id,d.count);}if(initial&&latest.cache_ready&&center())initial=false;updatePlayers(latest.players||[]);const j=latest.offline||latest.last_offline;const levels=latest.zoom?.dimensions?.find(d=>d.id===dim)?.levels||[];status.textContent=`${latest.status} · Zoom ${4-map.getZoom()} (source ${4-terrain._tileZoom})`;if(j)status.textContent+=` · ${j.mode||'render'}: ${j.regions_done}/${j.regions_total} regions, ${j.rendered} rendered, ${j.skipped||0} skipped, ${j.errors} errors${j.result?' · '+j.result:''}`;status.textContent+=` · ${Number(latest.render_rate||0).toFixed(1)} chunks/s · ${latest.zoom?.queued||0} aggregates pending`;if(levels.length)status.textContent+=' · '+levels.map(l=>`Z${l.level}:${l.published}`).join(' / ');if(latest.cache_ready&&enabledDimensions.some(Boolean))await terrain.refresh(dim);}catch(e){status.textContent=`HTTP status unavailable: ${e}`;}finally{busy=false;if(needsUpdate){needsUpdate=false;queueMicrotask(update);}}}
// Coalesce drag events; Leaflet creates new tiles during the grab.
map.on('dragstart',beginPrediction);map.on('drag',samplePrediction);map.on('dragend zoomstart',endPrediction);
let dragRefresh=null;map.on('move',()=>{if(dragRefresh!==null)return;dragRefresh=setTimeout(()=>{dragRefresh=null;update();},100);});
map.on('moveend zoomend resize',()=>{if(dragRefresh!==null){clearTimeout(dragRefresh);dragRefresh=null;}update();});light.onchange=()=>{for(const item of terrain.cells.values())clearCell(item);update();};update();setInterval(update,1000);
