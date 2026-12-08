'use strict';
// 0035: the physical zoom is retained at half steps. Virtual zoom never asks
// the server to render or selects a different physical level on its first notch.
const NATIVE_MIN=-5,NATIVE_MAX=3,DISPLAY_MAX=4,TILE=512;
const map=L.map('map',{crs:L.CRS.Simple,minZoom:NATIVE_MIN,maxZoom:DISPLAY_MAX,zoomSnap:.5,zoomDelta:.5,zoomAnimation:false,fadeAnimation:false,scrollWheelZoom:false,attributionControl:false}).setView([0,0],0);
const views=new Map(),markers=new Map();let dim='overworld',latest=null,initial=true,busy=false,hover=null,lastHover='',biomeBusy=false,needsUpdate=false;
const status=document.getElementById('status'),light=document.getElementById('light');

// 0054: only presentation preferences; no request changes terrain storage.
const dimensionIds=['overworld','the_nether','the_end'];
// 0070: preferences only; never use this cookie for identity or permissions.
const PREF_COOKIE='minedmap_preferences_v1';
function cleanPreferences(value){
 const v=value&&typeof value==='object'?value:{};
 const result={restore:false,light:false,pinned:false,stats:null,debug:false,chat:true,view:null};
 for(const k of ['restore','light','pinned','debug','chat'])if(typeof v[k]==='boolean')result[k]=v[k];
 if(typeof v.stats==='boolean')result.stats=v.stats;
 const p=v.view;
 if(p&&['overworld','the_nether','the_end'].includes(p.dimension)&&[p.x,p.z].every(n=>Number.isSafeInteger(n)&&Math.abs(n)<=30000000)&&Number.isFinite(p.zoom)&&p.zoom>=0&&p.zoom<=9&&Number.isInteger(p.zoom*2))result.view={dimension:p.dimension,x:p.x,z:p.z,zoom:p.zoom};
 return result;
}
function readPreferences(cookie){
 try{const item=cookie.split(';').map(s=>s.trim()).find(s=>s.startsWith(PREF_COOKIE+'='));return item?cleanPreferences(JSON.parse(decodeURIComponent(item.slice(PREF_COOKIE.length+1)))):null;}catch(e){return null;}
}
function preferenceCookie(p,secure){return PREF_COOKIE+'='+encodeURIComponent(JSON.stringify(cleanPreferences(p)))+'; Path=/; Max-Age=31536000; SameSite=Lax'+(secure?'; Secure':'');}
function startupView(shared,prefs,enabled){
 const allowed=v=>v&&enabled[['overworld','the_nether','the_end'].indexOf(v.dimension)]===true;
 return allowed(shared)?shared: prefs.restore&&allowed(prefs.view)?prefs.view:null;
}
// End pure preference helpers.
let prefs=readPreferences(document.cookie);
if(!prefs){prefs=cleanPreferences(null);try{prefs.pinned=localStorage.getItem('minedmap.pin-drawer')==='1';}catch(e){}}
let preferencesReady=false,preferenceTimer=null;
function savePreferences(){try{document.cookie=preferenceCookie(prefs,location.protocol==='https:');}catch(e){}}
function saveMapView(){
 if(!preferencesReady||!latest?.cache_ready||!enabledDimensions[dimensionIds.indexOf(dim)])return;
 const c=map.getCenter(),v={dimension:dim,x:Math.round(c.lng),z:Math.round(-c.lat),zoom:4-map.getZoom()};
 const checked=cleanPreferences({view:v}).view;if(!checked)return;
 prefs.view=checked;savePreferences();
}
function scheduleViewSave(){if(!preferencesReady)return;clearTimeout(preferenceTimer);preferenceTimer=setTimeout(saveMapView,200);}
let enabledDimensions=[true,true,true],statsOverride=prefs.stats,statsDefault=null;
light.checked=prefs.light;
const drawer=document.getElementById('drawer'),drawerTab=document.getElementById('drawer-tab'),statsCheck=document.getElementById('show-stats');
function showStats(value){statsCheck.checked=value;document.getElementById('stats-section').hidden=!value;for(const b of document.querySelectorAll('[data-dim] span'))b.hidden=!value;}
statsCheck.onchange=()=>{statsOverride=statsCheck.checked;prefs.stats=statsOverride;savePreferences();showStats(statsOverride);};
const pinCheck=document.getElementById('pin-drawer');
pinCheck.checked=prefs.pinned;
function syncDrawer(){drawer.classList.toggle('pinned',pinCheck.checked);drawerTab.setAttribute('aria-expanded',String(pinCheck.checked||drawer.classList.contains('open')||drawer.matches(':hover')));}
pinCheck.onchange=()=>{prefs.pinned=pinCheck.checked;savePreferences();syncDrawer();};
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
function stopDebugGrab(){debugPress=false;const d=map.dragging?._draggable;if(d&&(d._moving||d._moved||L.Draggable._dragging===d))d.finishDrag(true);}
function setRingDebug(value){
 value=Boolean(value&&debugAllowed);debugCheck.checked=value;if(debugOn===value)return;
 if(debugOn&&debugPress)stopDebugGrab();
 debugOn=value;debugPress=false;const center=map.getCenter(),zoom=map.getZoom();
 document.querySelector('main').classList.toggle('prediction-debug',value);debugFrame.hidden=!value;debugHUD.hidden=!value;document.getElementById('prediction-overview').hidden=!value;
 map.invalidateSize({pan:false,animate:false});map.setView(center,zoom,{animate:false});
 terrain.dropZoomSnapshot();terrain.syncRing();update();
}
debugCheck.onchange=()=>{prefs.debug=debugCheck.checked;savePreferences();setRingDebug(debugCheck.checked);};
function debugStart(e){if(!debugOn)return;const p=debugPointer(e);if(!p)return;if(e.type==='mousedown'&&e.button!==0)return;
 if(!insideFrame(p.clientX,p.clientY,debugFrame.getBoundingClientRect())){debugPress=false;e.preventDefault();e.stopImmediatePropagation();return;}debugPress=true;
}
function debugMove(e){if(!debugOn||!debugPress)return;const p=debugPointer(e);if(p&&!insideFrame(p.clientX,p.clientY,debugFrame.getBoundingClientRect())){stopDebugGrab();if(e.cancelable)e.preventDefault();e.stopImmediatePropagation();}}
for(const type of ['mousedown','touchstart'])map.getContainer().addEventListener(type,debugStart,{capture:true,passive:false});
for(const type of ['mousemove','touchmove','pointermove'])document.addEventListener(type,debugMove,{capture:true,passive:false});
for(const type of ['mouseup','touchend','touchcancel','pointercancel'])document.addEventListener(type,()=>{debugPress=false;},true);
window.addEventListener('blur',()=>{if(debugOn&&(debugPress))stopDebugGrab();});
function markDebugCell(layer,item){
 if(!debugOn){for(const el of [item.canvas,item.wrapper])if(el?.dataset.prefetch!==undefined){delete el.dataset.prefetch;delete el.dataset.load;delete el.dataset.level;}return;}
 const rank=layer.rank(item.c),role=rank===2&&item.retiredAt!=null&&(item.version!==null||item.fallback)?'retained':['visible','margin','unused'][rank];
 const state=item.pending!==null?'loading':item.version!==null||item.fallback?'ready':'waiting';
 for(const el of [item.canvas,item.wrapper])if(el){if(!debugOn){delete el.dataset.prefetch;delete el.dataset.load;continue;}el.dataset.prefetch=role;el.dataset.load=state;el.dataset.level=String(4-item.c.z);}
 if(debugOn)scheduleDebugPaint(layer);
}
let debugPaintFrame=null;
function scheduleDebugPaint(layer){if(!debugOn||debugPaintFrame!==null)return;debugPaintFrame=requestAnimationFrame(()=>{debugPaintFrame=null;if(debugOn&&terrain===layer)paintRingDebug(layer);});}
function paintRingDebug(layer){if(!debugOn)return;
 const counts=[0,0,0],ready=[0,0,0],loading=[0,0,0],items=[];
 for(const item of layer.cells.values()){
  const r=layer.rank(item.c);if(r>=2&&(item.retiredAt==null||item.version===null&&!item.fallback))continue;counts[r]++;if(item.version!==null||item.fallback)ready[r]++;if(item.pending!==null)loading[r]++;items.push({item,r});
 }
 const z=layer._tileZoom,levels=[4-z,4-Math.max(NATIVE_MIN,z-2)];
 const line=(i,name)=>`${name} Z${levels[i]}: ${ready[i]}/${counts[i]} ready · ${loading[i]} loading`;
 debugHUD.textContent=`RING DEBUG\n${line(0,'Visible')}\n${line(1,'Ring')}\nI/O: ${active}/${IO_LIMIT} · peripheral: ${activePeripheral}/${PREFETCH_CONCURRENCY}\nWhite: visible · blue: ring · amber: retained (${counts[2]})`;
 const overview=document.getElementById('prediction-overview'),ctx=overview.getContext('2d');
 const w=overview.width,hg=overview.height;ctx.clearRect(0,0,w,hg);ctx.fillStyle='#252525';ctx.fillRect(0,0,w,hg);ctx.imageSmoothingEnabled=false;
 if(!items.length||!Number.isInteger(z))return;
 const footprints=items.map(({item,r})=>{const s=2**(z-item.c.z);return {item,r,x:item.c.x*s,y:item.c.y*s,s};});
 const minX=Math.min(...footprints.map(p=>p.x)),minY=Math.min(...footprints.map(p=>p.y)),maxX=Math.max(...footprints.map(p=>p.x+p.s)),maxY=Math.max(...footprints.map(p=>p.y+p.s));
 const scale=Math.min((w-16)/(maxX-minX),(hg-16)/(maxY-minY)),ox=(w-(maxX-minX)*scale)/2,oy=(hg-(maxY-minY)*scale)/2;
 const colors=['#fff','#60a5fa','#d5a047'];
 footprints.sort((a,b)=>a.item.c.z-b.item.c.z||b.r-a.r);
 for(const p of footprints){const x=ox+(p.x-minX)*scale,y=oy+(p.y-minY)*scale,s=p.s*scale;if(p.item.version!==null||p.item.fallback)ctx.drawImage(p.item.canvas,x,y,s,s);}
 for(const p of footprints){const x=ox+(p.x-minX)*scale,y=oy+(p.y-minY)*scale,s=p.s*scale;ctx.strokeStyle=colors[p.r];ctx.lineWidth=1.5;ctx.setLineDash(p.item.pending!==null?[4,3]:p.item.version!==null||p.item.fallback?[]:[1,3]);ctx.strokeRect(x+.5,y+.5,Math.max(0,s-1),Math.max(0,s-1));if(s>=22){ctx.fillStyle='#111c';ctx.fillRect(x+2,y+2,22,12);ctx.fillStyle=colors[p.r];ctx.font='10px monospace';ctx.fillText('Z'+(4-p.item.c.z),x+4,y+12);}}
 ctx.setLineDash([]);
 // The two geographic zone boundaries are drawn in addition to tile borders.
 const plan=lodPlan(layer.viewport(),z);
 for(let i=1;i>=0;i--){const r=plan.ranges[i],f=2**(z-plan.levels[i]);const x=ox+(r.min.x*f-minX)*scale,y=oy+(r.min.y*f-minY)*scale;ctx.strokeStyle=colors[i];ctx.lineWidth=2;ctx.strokeRect(x,y,(r.max.x-r.min.x+1)*f*scale,(r.max.y-r.min.y+1)*f*scale);}
}

function applyInterface(v){if(!v)return;
 const limit=Number(v.parallel_loads);if(Number.isInteger(limit)&&limit>=1&&limit<=128){IO_LIMIT=limit;PREFETCH_CONCURRENCY=limit;pump();}
 const wasDebugAllowed=debugAllowed;debugAllowed=v.show_prediction_debug===true;debugOption.hidden=!debugAllowed;if(!debugAllowed&&debugOn)setRingDebug(false);if(debugAllowed&&!wasDebugAllowed&&prefs.debug)setRingDebug(true);
 enabledDimensions=v.show_dimensions.map(Boolean);const any=enabledDimensions.some(Boolean);
 for(const b of document.querySelectorAll('[data-dim]'))b.hidden=!enabledDimensions[dimensionIds.indexOf(b.dataset.dim)];
 document.getElementById('no-dimensions').hidden=any;
 if(any&&!enabledDimensions[dimensionIds.indexOf(dim)])select(dimensionIds[enabledDimensions.indexOf(true)]);
 if(!any){terrain.dropZoomSnapshot();for(const item of terrain.cells.values())cancel(item);}
 statsDefault=v.show_stats;showStats(statsOverride??statsDefault);
 document.getElementById('coords').hidden=!v.show_coordinates;document.getElementById('biome').hidden=!v.show_biome;
 drawer.style.setProperty('--panel-opacity',String(v.panel_opacity/100));
 const overlay=document.getElementById('map-overlay');overlay.style.color=v.text_color;overlay.style.fontSize=v.text_size+'px';
}

// 0060: bound both header and body reads. Abort obsolete requests, too.
const HTTP_TIMEOUT=8000;
async function httpRead(path,kind,signal,ms=HTTP_TIMEOUT,options={}){
 const controller=new AbortController(),abort=()=>controller.abort();let timedOut=false;
 signal?.addEventListener('abort',abort,{once:true});if(signal?.aborted)abort();
 const timer=setTimeout(()=>{timedOut=true;abort();},ms);
 try{const r=await fetch(path,{...options,signal:controller.signal,cache:'no-store'});if(!r.ok)throw Error(String(r.status));return await r[kind]();}
 catch(e){if(timedOut)throw Error(`HTTP timeout: ${path}`);throw e;}
 finally{clearTimeout(timer);signal?.removeEventListener('abort',abort);}
}
function json(path){return httpRead(path,'json');}
const lastErrors=new Map();
function reportError(where,e){const message=String(e?.message||e);if(message==='obsolete'||e?.name==='AbortError')return;
 const key=where+' '+message,now=performance.now();if(now-(lastErrors.get(key)??-Infinity)<5000)return;
 if(lastErrors.size>=64)lastErrors.delete(lastErrors.keys().next().value);lastErrors.set(key,now);console.warn('[MinedMap]',where,message);
}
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
async function initZ1(){if(!z1Init){z1Init=(async()=>{z1Worker=new Worker('/z1-worker.js');z1Worker.onmessage=e=>{const p=z1Waiting.get(e.data.id);if(!p)return;z1Waiting.delete(e.data.id);clearTimeout(p.timer);e.data.error?p.reject(Error(e.data.error)):p.resolve(e.data.result);};await workerCall({init:true,bytes:await httpRead('/z1-atlas.bin','arrayBuffer')});})().catch(e=>{z1Worker?.terminate();z1Worker=null;z1Init=null;throw e;});}return z1Init;}
function parseTile(url){const u=new URL(url,location.origin);const m=u.pathname.match(/^\/zoom-tile\/([^/]+)\/(\d+)\/(-?\d+)\/(-?\d+)\/([^/]+)$/);if(!m)return null;return {dim:m[1],level:Number(m[2]),x:Number(m[3]),z:Number(m[4]),kind:m[5],key:u.pathname+u.search};}
async function z1Bitmap(url,signal){await initZ1();const raw=await workerCall({bytes:await httpRead(url,'arrayBuffer',signal)});if(signal.aborted)throw Error('obsolete');const bitmap=await createImageBitmap(new ImageData(new Uint8ClampedArray(raw),512,512));return bitmap;}
async function composeLevel(parsed,signal){const factor=1<<(parsed.level-1);const canvas=(typeof OffscreenCanvas!=='undefined')?new OffscreenCanvas(512,512):Object.assign(document.createElement('canvas'),{width:512,height:512});canvas.width=512;canvas.height=512;const ctx=canvas.getContext('2d',{alpha:true});ctx.imageSmoothingEnabled=false;ctx.clearRect(0,0,512,512);const childSize=512/factor;for(let dz=0;dz<factor;dz++)for(let dx=0;dx<factor;dx++){const cx=parsed.x*factor+dx,cz=parsed.z*factor+dz;const child=`/zoom-tile/${parsed.dim}/1/${cx}/${cz}/blocks.bin`;if(signal.aborted)throw Error("obsolete");try{const bmp=await z1Bitmap(child,signal);try{ctx.drawImage(bmp,dx*childSize,dz*childSize,childSize,childSize);}finally{bmp.close();}}catch(e){if(signal.aborted||e.message!=="404")throw e;}}if(signal.aborted)throw Error('obsolete');const out=await createImageBitmap(canvas);return out;}
async function browserBitmap(url,signal){const parsed=parseTile(url);if(!parsed)throw Error('unparsed tile');if(parsed.level===1&&parsed.kind==='blocks.bin')return z1Bitmap(url,signal);if(parsed.level===2&&parsed.kind==='map.webp')return composeLevel(parsed,signal);return createImageBitmap(await httpRead(url,'blob',signal));}

// 0058: a single static ring, in its own physical tile coordinates.
let IO_LIMIT=32,PREFETCH_CONCURRENCY=32;
function containsCell(range,c){return c.x>=range.min.x&&c.x<=range.max.x&&c.y>=range.min.y&&c.y<=range.max.y;}
function expandRange(range,n){return {min:{x:range.min.x-n,y:range.min.y-n},max:{x:range.max.x+n,y:range.max.y+n}};}
function shrinkPixelRange(range,inset){const x=(range.max.x-range.min.x)*inset,y=(range.max.y-range.min.y)*inset;return {min:{x:range.min.x+x,y:range.min.y+y},max:{x:range.max.x-x,y:range.max.y-y}};}
function lodKey(c){return `${c.z}/${c.x}/${c.y}`;}
function projectRange(r,fromZ,toZ){const f=2**(fromZ-toZ);return {min:{x:Math.floor(r.min.x/f),y:Math.floor(r.min.y/f)},max:{x:Math.ceil((r.max.x+1)/f)-1,y:Math.ceil((r.max.y+1)/f)-1}};}
function coversCell(inner,innerZ,c){const f=2**(innerZ-c.z);return c.x*f>=inner.min.x&&c.y*f>=inner.min.y&&(c.x+1)*f<=inner.max.x+1&&(c.y+1)*f<=inner.max.y+1;}
function lodPlan(range,z){
 const coarse=Math.max(NATIVE_MIN,z-2),outer=expandRange(projectRange(range,z,coarse),1),cells=new Map();
 for(let y=outer.min.y;y<=outer.max.y;y++)for(let x=outer.min.x;x<=outer.max.x;x++){
  const c={x,y,z:coarse,rank:1};if(!coversCell(range,z,c))cells.set(lodKey(c),c);
 }
 return {cells,levels:[z,coarse],ranges:[range,outer]};
}

// 0058: visible first; 0061 uses depth priority, not a completion barrier.
const jobs=[];let active=0,activePeripheral=0,pumpScheduled=false;
function pumpSoon(){if(!pumpScheduled){pumpScheduled=true;queueMicrotask(()=>{pumpScheduled=false;pump();});}}
function pump(){
 for(let i=jobs.length-1;i>=0;i--)if(jobs[i].signal.aborted||jobs[i].priority()>10){const [j]=jobs.splice(i,1);j.reject(Error('obsolete'));}
 while(active<IO_LIMIT&&jobs.length){
  let i=-1,best=Infinity;
  for(let k=0;k<jobs.length;k++){const p=jobs[k].priority();if(p>10||(p===10&&activePeripheral>=PREFETCH_CONCURRENCY))continue;if(p<best){best=p;i=k;}}
  if(i<0)return;
  const [j]=jobs.splice(i,1),pred=best===10;active++;if(pred)activePeripheral++;
  const controller=new AbortController(),abort=()=>controller.abort();
  j.signal.addEventListener('abort',abort,{once:true});if(j.signal.aborted)abort();const timer=setTimeout(abort,20000);
  Promise.resolve().then(()=>{if(controller.signal.aborted)throw Error('obsolete');return j.run(controller.signal);}).then(result=>{
   if(controller.signal.aborted){result?.close?.();j.reject(Error('obsolete'));return;}
   j.resolve(result);
  },j.reject).finally(()=>{clearTimeout(timer);j.signal.removeEventListener('abort',abort);active--;if(pred)activePeripheral--;pumpSoon();});
 }
}
function queueIO(run,signal,priority){return new Promise((resolve,reject)=>{jobs.push({run,signal,priority,resolve,reject});pumpSoon();});}
function fetchTile(url,signal,priority){return queueIO(s=>browserBitmap(url,s),signal,priority);}
function fetchChildren(url,signal,priority){return queueIO(async s=>(await httpRead(url,'json',s)).children,signal,priority);}
function cancel(item){item.controller?.abort();item.controller=null;item.pending=null;}
function clearCell(item){cancel(item);item.empty=false;item.canvas.style.backgroundColor='';item.canvas.getContext('2d').clearRect(0,0,TILE,TILE);item.version=null;item.fallback=false;item.fallbackKey=null;item.nativeVersion=null;item.rootOpaque=false;item.provisional=false;item.nativeOnly=false;item.seedSignature=null;item.lit=null;item.retryAt=0;item.paintId++;}
// 0055: breadth-first sparse recursion. A published tile is not a full mask.
function fallbackRect(level,c,childLevel,x,z){const factor=2**(level-childLevel),side=TILE/factor;return [(x-c.x*factor)*side,(z-c.y*factor)*side,side,side];}
function hasAlphaHole(data){for(let i=3;i<data.length;i+=4)if(data[i]===0)return true;return false;}
// 0061: independent roots and branches. The I/O queue orders ready work by depth.
async function walkFallback(root,o){
 let complete=true,rootOpaque=false;
 async function visit(n){
  if(!o.valid()||!o.hasHole(n)||o.skip?.(n))return;
  if(n[3]!=null){try{await o.draw(n);}catch(err){if(!o.valid()||o.skip?.(n))return;complete=false;o.onError?.(err,n);}}
  if(!o.valid()||o.skip?.(n))return;
  const holes=o.hasHole(n);
  if(n===root)rootOpaque=!holes&&n[3]!=null;
  if(!holes||n[0]<=1)return;
  let children;try{children=await o.children(n);}catch(err){if(o.valid()&&!o.skip?.(n)){complete=false;o.onError?.(err,n);}return;}
  if(!o.valid())return;
  await Promise.all(children.map(visit));
 }
 await visit(root);
 return {complete,rootOpaque};
}
function requestCell(layer,item,d,lit,revision,subtree){
 const {c,canvas}=item,level=4-c.z,version=`${subtree}/${lit}`,nativeVersion=`${revision}/${lit}`;
 if(item.pending!==null||performance.now()<(item.retryAt||0))return;item.empty=false;if(item.version===version&&(!item.nativeOnly||!layer.isVisible(c)))return;
 if(!layer.isVisible(c)&&item.version!==null&&item.nativeVersion===nativeVersion){item.version=version;return;}
 if(item.rootOpaque&&item.nativeVersion===nativeVersion){item.version=version;return;}
 const controller=new AbortController(),signal=controller.signal;item.controller=controller;item.pending=version;
 const valid=()=>!signal.aborted&&terrain===layer&&dim===d&&light.checked===lit&&layer.cells.get(layer.key(c))===item&&item.controller===controller&&layer.isWanted(c);
 const priority=n=>!valid()?11:layer.isVisible(c)?Math.max(0,level-n[0]):n[0]===level?10:11;
 (async()=>{let scratch=null,source=null,deferredChildren=false;try{
  scratch=document.createElement('canvas');scratch.width=scratch.height=TILE;
  const ctx=scratch.getContext('2d',{willReadFrequently:true});ctx.imageSmoothingEnabled=false;
  if(lit){source=document.createElement('canvas');source.width=source.height=TILE;}
  const rect=n=>fallbackRect(level,c,n[0],n[1],n[2]);
  const result=await walkFallback([level,c.x,c.y,revision],{
   valid,skip:n=>{if(n[0]!==level&&!layer.isVisible(c)){deferredChildren=true;return true;}return false;},onError:(e,n)=>reportError(`tile Z${n[0]} ${n[1]}/${n[2]}`,e),hasHole:n=>hasAlphaHole(ctx.getImageData(...rect(n)).data),
   children:n=>{const [l,x,z]=n;if(!layer.isVisible(c)){deferredChildren=true;return Promise.resolve([]);}return fetchChildren(`/zoom-fallback/${d}/${l}/${x}/${z}/children.json`,signal,()=>priority(n));},
   draw:async n=>{const [l,x,z,rev]=n,base=`/zoom-tile/${d}/${l}/${x}/${z}`,r=rect(n);let a=null,b=null;
    try{
     a=await fetchTile(`${base}/${l===1?'blocks.bin':'map.webp'}?v=0061-${rev}`,signal,()=>priority(n));
     if(lit)b=await fetchTile(`${base}/light.webp?v=0061-${rev}`,signal,()=>priority(n));
     if(!valid())throw Error('obsolete');if(!layer.isVisible(c)&&l!==level){deferredChildren=true;return;}let img=a;
     // A light overlay may not turn a missing terrain pixel into opaque coverage.
     if(b){const sc=source.getContext('2d');sc.imageSmoothingEnabled=false;sc.globalCompositeOperation='source-over';sc.globalAlpha=1;sc.clearRect(0,0,TILE,TILE);sc.drawImage(a,0,0,TILE,TILE);sc.globalCompositeOperation='source-atop';sc.globalAlpha=.75;sc.drawImage(b,0,0,TILE,TILE);sc.globalAlpha=1;sc.globalCompositeOperation='source-over';img=source;}
     // Coarser/target pixels already painted win; descendants only fill gaps.
     ctx.globalCompositeOperation='destination-over';ctx.drawImage(img,...r);ctx.globalCompositeOperation='source-over';
     const dest=canvas.getContext('2d');dest.imageSmoothingEnabled=false;dest.drawImage(scratch,...r,...r);item.fallback=true;item.lit=lit;item.paintId++;markDebugCell(layer,item);
    }finally{a?.close();b?.close();}
   }
  });
  if(valid()&&result.complete){commitPixels(item,scratch,!deferredChildren,layer.isVisible(c));if(!deferredChildren)layer.resolveZoomSnapshot(item);item.version=version;item.nativeVersion=nativeVersion;item.rootOpaque=result.rootOpaque;item.fallback=!result.rootOpaque;item.provisional=false;item.nativeOnly=deferredChildren;item.lit=lit;item.paintId++;item.retryAt=0;}else if(valid()){item.retryAt=performance.now()+2000;}
 }catch(e){if(valid()){item.retryAt=performance.now()+2000;reportError(`tile Z${level} ${c.x}/${c.y}`,e);}}finally{if(scratch){scratch.width=0;scratch.height=0;}if(source){source.width=0;source.height=0;}if(item.controller===controller){item.pending=null;item.controller=null;markDebugCell(layer,item);}}})();
}
// 0062: retention is a short, hidden cache of formerly visible native pixels.
// Time AND distance are hard limits. Old coarse ring cells are never retained.
const RETAIN_MS=900,RETAIN_MARGIN=1,RETAIN_MAX=16;
function retainPixels(item,view,z,now){
 if(!Number.isInteger(z)||item.wasVisible!==true||item.c.z!==z)return false;
 if(!item.canvas.width||(!item.fallback&&item.version===null)||item.empty)return false;
 return item.retiredAt!=null&&now-item.retiredAt<RETAIN_MS&&containsCell(expandRange(view,RETAIN_MARGIN),item.c)&&!containsCell(view,item.c);
}
function hideRetained(item){
 if(item.canvas.style.visibility!=='hidden')item.canvas.style.visibility='hidden';
 if(item.wrapper){item.wrapper.remove();item.wrapper=null;}
}
function showWanted(item){
 if(!item.canvas.width){item.canvas.width=item.canvas.height=TILE;}
 if(item.canvas.style.visibility==='hidden')item.canvas.style.visibility='';
 item.retiredAt=null;
}
function discardAttached(item){
 // Leaflet still owns this element. Drop its backing store; restore on reuse.
 clearCell(item);item.canvas.width=item.canvas.height=0;hideRetained(item);
}
function commitPixels(item,scratch,authoritative,visible){
 // Never blend the final result over an old provisional image. The scratch
 // already contains every successfully traversed child in parent-first order.
 const dest=item.canvas.getContext('2d');dest.clearRect(0,0,TILE,TILE);dest.drawImage(scratch,0,0);
 // The coarse ring may geometrically overlap native tiles at its edges.
 // Confirmed transparent native pixels must show the map background, not that ring.
 item.canvas.style.backgroundColor=authoritative&&visible?'#303030':'';
}
function confirmEmpty(item,visible){
 if(!item.empty||item.pending!==null||item.version!==null||item.fallback)clearCell(item);
 item.empty=true;item.canvas.style.backgroundColor=visible?'#303030':'';
}

const dimensionCounts=new Map();
// 0063: one display-only snapshot, in world pixel coordinates at the old Z.
// Never seed a native canvas with these pixels or consult it for coverage.
const ZOOM_TRANSITION_MAX_SIDE=4096,ZOOM_TRANSITION_MAX_PIXELS=4194304;
function zoomSnapshotGeometry(center,size,scale){
 const x=Math.floor(center.x-size.x/(2*scale)),y=Math.floor(center.y-size.y/(2*scale));
 const w=Math.ceil(center.x+size.x/(2*scale))-x,h=Math.ceil(center.y+size.y/(2*scale))-y;
 if(!(w>0&&h>0&&Number.isFinite(w)&&Number.isFinite(h)))return null;
 const density=Math.min(1,ZOOM_TRANSITION_MAX_SIDE/w,ZOOM_TRANSITION_MAX_SIDE/h,Math.sqrt(ZOOM_TRANSITION_MAX_PIXELS/(w*h)));
 const width=Math.max(1,Math.floor(w*density)),height=Math.max(1,Math.floor(h*density));
 return {x,y,w,h,width,height,sx:width/w,sy:height/h};
}
function snapshotTileRect(snapshot,c){
 const scale=2**(snapshot.z-c.z);
 return [(c.x*TILE*scale-snapshot.x)*snapshot.sx,(c.y*TILE*scale-snapshot.y)*snapshot.sy,TILE*scale*snapshot.sx,TILE*scale*snapshot.sy];
}
function snapshotBounds(s,x,y,w,h){
 // Shared rounded boundaries avoid erasing a neighbouring unresolved pixel.
 const l=Math.max(0,Math.round(x)),t=Math.max(0,Math.round(y)),r=Math.min(s.canvas.width,Math.round(x+w)),b=Math.min(s.canvas.height,Math.round(y+h));
 return r>l&&b>t?[l,t,r,b]:null;
}
function snapshotIntersection(a,b){
 const r=[Math.max(a[0],b[0]),Math.max(a[1],b[1]),Math.min(a[2],b[2]),Math.min(a[3],b[3])];
 return r[2]>r[0]&&r[3]>r[1]?r:null;
}
function snapshotSubtract(a,b){
 const i=snapshotIntersection(a,b);if(!i)return [a];
 return [[a[0],a[1],a[2],i[1]],[a[0],i[3],a[2],a[3]],[a[0],i[1],i[0],i[3]],[i[2],i[1],a[2],i[3]]].filter(r=>r[2]>r[0]&&r[3]>r[1]);
}
function snapshotAdd(s,r){
 if(!r)return;let parts=[r];for(const old of s.remaining)parts=parts.flatMap(p=>snapshotSubtract(p,old));s.remaining.push(...parts);
}
function snapshotErase(s,r){
 if(!r)return;
 s.ctx.clearRect(r[0],r[1],r[2]-r[0],r[3]-r[1]);
 s.remaining=s.remaining.flatMap(p=>snapshotSubtract(p,r));
}
function eraseSnapshotTile(s,c){snapshotErase(s,snapshotBounds(s,...snapshotTileRect(s,c)));}
function snapshotClip(s,r){
 if(!r){snapshotErase(s,[0,0,s.canvas.width,s.canvas.height]);return;}
 for(const outside of snapshotSubtract([0,0,s.canvas.width,s.canvas.height],r))snapshotErase(s,outside);
}
function snapshotCarry(old,s){
 if(!old||!old.remaining.length)return;
 const scale=2**(s.z-old.z),x=(old.x*scale-s.x)*s.sx,y=(old.y*scale-s.y)*s.sy,w=old.w*scale*s.sx,h=old.h*scale*s.sy;
 if(!snapshotBounds(s,x,y,w,h))return;
 s.ctx.drawImage(old.canvas,x,y,w,h);
 for(const r of old.remaining)snapshotAdd(s,snapshotBounds(s,x+r[0]*w/old.canvas.width,y+r[1]*h/old.canvas.height,(r[2]-r[0])*w/old.canvas.width,(r[3]-r[1])*h/old.canvas.height));
}
function snapshotSource(item,previous,wanted,lit){
 const native=item.c.z===previous&&item.wasVisible===true;
 return item.canvas.width>0&&item.canvas.style.visibility!=='hidden'&&!item.provisional&&(native||wanted.has(lodKey(item.c)))&&(native&&item.empty||item.lit===lit&&(item.version!==null||item.fallback));
}

const Terrain=L.GridLayer.extend({
 initialize(options){
  L.GridLayer.prototype.initialize.call(this,options);this.cells=new Map();this.lodWanted=new Map();this.indexJobs=new Map();this.disposing=false;this.retentionTimer=null;this.retentionDeadline=Infinity;this.zoomSwitching=false;
  this.prefetchPane=map.getPane('minedmap-prefetch')||map.createPane('minedmap-prefetch');this.prefetchPane.style.zIndex='190';this.prefetchPane.style.pointerEvents='none';
  this.on('tileunload',e=>{const k=this.key(e.coords),item=this.cells.get(k);if(item?.canvas!==e.tile)return;item.attached=false;if(this.zoomSwitching){hideRetained(item);return;}
   if(!this.disposing&&this.isWanted(item.c)){showWanted(item);this.positionCell(item);return;}
   if(!this.disposing&&this.retainCell(item)){hideRetained(item);this.scheduleRetention(item.retiredAt+RETAIN_MS);return;}
   this.releaseCell(item);this.cells.delete(k);
  });
 },
 dropZoomSnapshot(){
  const snap=this.zoomSnapshot;if(!snap)return;this.zoomSnapshot=null;snap.canvas.remove();snap.canvas.width=0;snap.canvas.height=0;
 },
 startZoomSnapshot(center,zoom,previous,target){
  const old=this.zoomSnapshot;
  if(this.disposing||!enabledDimensions.some(Boolean)){this.dropZoomSnapshot();return;}
  const geometry=zoomSnapshotGeometry(map.project(center,previous),map.getSize(),map.getZoomScale(zoom,previous));if(!geometry)return;
  const sources=[...this.cells.values()].filter(item=>snapshotSource(item,previous,this.lodWanted,light.checked)).sort((a,b)=>a.c.z-b.c.z);
  if(!old&&!sources.length)return;
  const canvas=document.createElement('canvas');canvas.width=geometry.width;canvas.height=geometry.height;
  Object.assign(canvas.style,{position:'absolute',pointerEvents:'none',imageRendering:'pixelated'});
  const ctx=canvas.getContext('2d');if(!ctx)return;ctx.imageSmoothingEnabled=false;
  const snap={...geometry,z:previous,target,canvas,ctx,remaining:[]};
  // Carry unresolved history before releasing its backing store. Current
  // authoritative native tiles replace it, including transparent/empty areas.
  snapshotCarry(old,snap);
  for(const item of sources){
   const rect=snapshotTileRect(snap,item.c),bounds=snapshotBounds(snap,...rect);if(!bounds)continue;
   const authoritative=item.c.z===previous&&item.wasVisible&&(item.empty||item.version!==null&&!item.nativeOnly);
   if(authoritative)snapshotErase(snap,bounds);
   if(item.empty)continue;
   ctx.drawImage(item.canvas,...rect);snapshotAdd(snap,bounds);
  }
  if(snap.remaining.length){
   const pane=map.getPane('minedmap-zoom-transition')||map.createPane('minedmap-zoom-transition');pane.style.zIndex='185';pane.style.pointerEvents='none';pane.append(canvas);
   this.dropZoomSnapshot();this.zoomSnapshot=snap;this.positionZoomSnapshot();
  }else{this.dropZoomSnapshot();canvas.width=canvas.height=0;}
 },
 positionZoomSnapshot(){
  const snap=this.zoomSnapshot;if(!snap)return;const scale=map.getZoomScale(map.getZoom(),snap.z),origin=map.getPixelOrigin();
  L.DomUtil.setPosition(snap.canvas,L.point(snap.x*scale,snap.y*scale).subtract(origin));snap.canvas.style.width=snap.w*scale+'px';snap.canvas.style.height=snap.h*scale+'px';
 },
 clipZoomSnapshot(){
  const snap=this.zoomSnapshot;if(!snap)return;
  const center=map.project(map.getCenter(),snap.z),size=map.getSize(),scale=map.getZoomScale(map.getZoom(),snap.z),inset=debugOn?DEBUG_INSET:0;
  const w=size.x*(1-2*inset)/scale,h=size.y*(1-2*inset)/scale;
  snapshotClip(snap,snapshotBounds(snap,(center.x-w/2-snap.x)*snap.sx,(center.y-h/2-snap.y)*snap.sy,w*snap.sx,h*snap.sy));
  if(!snap.remaining.length)this.dropZoomSnapshot();
 },
 resolveZoomSnapshot(item){
  const snap=this.zoomSnapshot;if(!snap||item.c.z!==snap.target||item.c.z!==this._tileZoom||!this.isVisible(item.c))return;
  eraseSnapshotTile(snap,item.c);if(!snap.remaining.length)this.dropZoomSnapshot();
 },
 releaseCell(item){cancel(item);item.wrapper?.remove();item.wrapper=null;item.canvas.width=0;item.canvas.height=0;},
 onRemove(m){this.disposing=true;this.dropZoomSnapshot();clearTimeout(this.retentionTimer);this.retentionTimer=null;this.retentionDeadline=Infinity;for(const job of this.indexJobs.values())job.controller.abort();this.indexJobs.clear();try{L.GridLayer.prototype.onRemove.call(this,m);}finally{for(const item of this.cells.values())this.releaseCell(item);this.cells.clear();this.lodWanted.clear();}},
 getEvents(){const e=L.GridLayer.prototype.getEvents.call(this);delete e.viewprereset;return e;},
 // Keep virtual half-step grid and transition snapshots; physical Z stays fixed.
 _setView(center,zoom,noPrune,noUpdate){
  const previous=this._tileZoom,z=nativeZoom(zoom,previous),changed=Number.isInteger(previous)&&z!==previous;
  if(changed){
   this.startZoomSnapshot(center,zoom,previous,z);
   this.zoomSwitching=true;this.lodWanted.clear();
   for(const job of this.indexJobs.values())job.controller.abort();this.indexJobs.clear();
   for(const item of this.cells.values()){
    cancel(item);item.retiredAt=null;item.wasVisible=false;hideRetained(item);
    // Partial compositions may contain old provisional pixels. Never promote
    // those across physical zooms; exact completed canvases can be reused.
    if(item.version===null||item.provisional)clearCell(item);
   }
  }
  try{
   if(changed)this._removeAllTiles();
   // Old pixels are isolated in the temporary display pane, never in native cells.
   L.GridLayer.prototype._setView.call(this,center,z,noPrune,noUpdate);this._setZoomTransforms(center,zoom);
  }finally{this.zoomSwitching=false;}
  this.positionZoomSnapshot();
  if(Number.isInteger(previous)&&Number.isInteger(this._tileZoom)&&!this.disposing)this.syncRing();
 },
 key(c){return lodKey(c);},
 viewport(){const center=map.getCenter(),size=map.getSize(),key=`${center.lat}/${center.lng}/${map.getZoom()}/${this._tileZoom}/${size.x}/${size.y}/${debugOn}`;
  if(this.viewportKey===key&&this.viewportRange)return this.viewportRange;
  const bounds=this._getTiledPixelBounds(center),r=debugOn?shrinkPixelRange(bounds,DEBUG_INSET):bounds;
  this.viewportKey=key;return this.viewportRange=this._pxBoundsToTileRange(L.bounds(L.point(r.min.x,r.min.y),L.point(r.max.x,r.max.y)));},
 isVisible(c){return c.z===this._tileZoom&&containsCell(this.viewport(),c);},
 rank(c){if(this.disposing||!enabledDimensions.some(Boolean))return 2;if(this.isVisible(c))return 0;return this.lodWanted.get(this.key(c))?.rank??2;},
 isWanted(c){return this.rank(c)<2;},
 retainCell(item){
  if(this.disposing||!enabledDimensions.some(Boolean)||item.wasVisible!==true||item.c.z!==this._tileZoom)return false;
  if(item.retiredAt==null)item.retiredAt=performance.now();
  if(item.pending!==null)cancel(item);
  return retainPixels(item,this.viewport(),this._tileZoom,performance.now());
 },
 scheduleRetention(deadline){
  if(this.disposing||this.retentionTimer!==null&&this.retentionDeadline<=deadline)return;
  clearTimeout(this.retentionTimer);this.retentionDeadline=deadline;
  this.retentionTimer=setTimeout(()=>{this.retentionTimer=null;this.retentionDeadline=Infinity;if(!this.disposing)this.syncRing();},Math.max(1,Math.ceil(deadline-performance.now())));
 },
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
  if(item.rootOpaque||item.empty||item.version!==null&&!item.nativeOnly||!this.isVisible(item.c))return;
  const sources=[];for(const old of this.cells.values())if(old!==item&&old.c.z<item.c.z&&this.isWanted(old.c)&&old.lit===light.checked&&(old.version!==null||old.fallback)&&old.canvas.width){const rect=transitionRect(old.c,item.c);if(rect)sources.push({old,rect});}
  if(!sources.length)return;
  sources.sort((a,b)=>b.old.c.z-a.old.c.z);const signature=sources.map(({old})=>`${this.key(old.c)}:${old.paintId}`).join('|');if(item.seedSignature===signature)return;
  const ctx=item.canvas.getContext('2d');ctx.imageSmoothingEnabled=false;ctx.globalCompositeOperation='destination-over';
  try{for(const {old,rect} of sources)ctx.drawImage(old.canvas,...rect);}finally{ctx.globalCompositeOperation='source-over';}
  item.seedSignature=signature;item.provisional=true;item.fallback=true;item.lit=light.checked;item.paintId++;
 },
 makeCell(c,attached){const canvas=document.createElement('canvas');canvas.width=canvas.height=TILE;canvas.style.imageRendering='pixelated';const fallback=false;const item={canvas,c,attached,wrapper:null,version:null,nativeVersion:null,rootOpaque:false,pending:null,controller:null,fallback,fallbackKey:null,provisional:fallback,nativeOnly:false,seedSignature:null,paintId:0,retryAt:0,empty:false,wasVisible:false,lit:fallback?light.checked:null};this.cells.set(this.key(c),item);if(attached&&!this.zoomSwitching)this.seedCell(item);return item;},
 createTile(c){const old=this.cells.get(this.key(c));if(old&&!old.attached){old.wrapper?.remove();old.wrapper=null;old.attached=true;old.c=c;showWanted(old);if(!this.zoomSwitching)this.seedCell(old);return old.canvas;}if(old)this.releaseCell(old);return this.makeCell(c,true).canvas;},
 syncRing(){
  const z=this._tileZoom;if(!Number.isInteger(z)||this.disposing)return;
  const view=this.viewport(),plan=lodPlan(view,z),enabled=enabledDimensions.some(Boolean);this.lodWanted=enabled?plan.cells:new Map();
  // Leaflet's grid update can lag behind drag events. Create the newly visible
  // native cells first, so an outgoing coarse tile is not discarded before its
  // pixels have been handed off. Leaflet subsequently attaches the same canvas.
  if(enabled)for(let y=view.min.y;y<=view.max.y;y++)for(let x=view.min.x;x<=view.max.x;x++){
   const c=L.extend(L.point(x,y),{z});const item=this.cells.get(this.key(c))||this.makeCell(c,false);showWanted(item);item.wasVisible=true;
  }
  // Seed the visible target before retiring previous coarse sources.
  // They may no longer be in the new plan, but their pixels are already useful.
  if(enabled)for(const item of this.cells.values())if(this.isVisible(item.c))this.seedCell(item);
  for(const c of this.lodWanted.values())if(!this.cells.has(this.key(c)))this.makeCell(L.extend(L.point(c.x,c.y),{z:c.z}),false);
  const retained=[];
  for(const [k,item] of this.cells){
   if(this.isWanted(item.c)){
    const visible=this.isVisible(item.c);showWanted(item);item.wasVisible=visible;
    if(!item.attached)this.positionCell(item);
    if(item.empty||item.version!==null&&!item.nativeOnly&&!item.provisional){item.canvas.style.backgroundColor=visible?'#303030':'';if(visible)this.resolveZoomSnapshot(item);}
    markDebugCell(this,item);continue;
   }
   if(this.retainCell(item)){hideRetained(item);retained.push([k,item]);continue;}
   if(!item.attached){this.releaseCell(item);this.cells.delete(k);}else if(item.canvas.width||item.pending!==null)discardAttached(item);
   if(item.attached)markDebugCell(this,item);
  }
  retained.sort((a,b)=>b[1].retiredAt-a[1].retiredAt);
  for(const [i,[k,item]] of retained.entries()){
   if(i<RETAIN_MAX){this.scheduleRetention(item.retiredAt+RETAIN_MS);markDebugCell(this,item);continue;}
   if(!item.attached){this.releaseCell(item);this.cells.delete(k);}else{discardAttached(item);markDebugCell(this,item);}
  }
  this.positionZoomSnapshot();this.clipZoomSnapshot();pump();scheduleDebugPaint(this);
 },
 async refresh(dimension){
  const z=this._tileZoom;if(!Number.isInteger(z)||this.disposing)return;this.syncRing();
  const groups=new Map();for(const item of this.cells.values())if(this.isWanted(item.c)){const l=item.c.z;if(!groups.has(l))groups.set(l,[]);groups.get(l).push(item);}
  for(const [physical,job] of this.indexJobs)if(!groups.has(physical)){job.controller.abort();this.indexJobs.delete(physical);}
  // Index reads are independent of tile completion and of each other.
  for(const [physical,cells] of [...groups.entries()].sort((a,b)=>b[0]-a[0])){
   const xs=cells.map(v=>v.c.x),zs=cells.map(v=>v.c.y),level=4-physical,lit=light.checked;
   const url=`/zoom-index/${dimension}/${level}/${Math.min(...xs)}/${Math.min(...zs)}/${Math.max(...xs)}/${Math.max(...zs)}.json`;
   const key=`${z}/${lit}/${url}`,old=this.indexJobs.get(physical),now=performance.now();
   if(old?.key===key&&(old.pending||now-old.started<1000))continue;
   old?.controller.abort();const controller=new AbortController(),job={key,controller,pending:true,started:now};this.indexJobs.set(physical,job);
   const current=()=>!controller.signal.aborted&&this.indexJobs.get(physical)===job&&this===terrain&&dimension===dim&&z===this._tileZoom&&lit===light.checked&&!this.disposing;
   httpRead(url,'json',controller.signal).then(data=>{
    if(!current()||data.limited||!Array.isArray(data.coverage))return;
    const coverage=new Map((data.coverage||[]).map(([x,y,token,rev])=>[`${x}/${y}`,{token,rev}]));
    const range=projectRange(this.viewport(),z,physical),cx=(range.min.x+range.max.x)/2,cy=(range.min.y+range.max.y)/2,dist=c=>Math.hypot(c.x-cx,c.y-cy);
    cells.sort((a,b)=>this.rank(a.c)-this.rank(b.c)||dist(a.c)-dist(b.c));
    for(const item of cells){const {c}=item;if(this.cells.get(this.key(c))!==item||!this.isWanted(c))continue;
     const info=coverage.get(`${c.x}/${c.y}`),visible=this.isVisible(c);
     if(!info||!visible&&info.rev==null){confirmEmpty(item,visible);if(visible)this.resolveZoomSnapshot?.(item);markDebugCell(this,item);continue;}
     item.empty=false;
     requestCell(this,item,dimension,lit,info.rev,info.token);
    }
    scheduleDebugPaint(this);
   }).catch(e=>{if(current())reportError('index',e);}).finally(()=>{job.pending=false;});
  }
  scheduleDebugPaint(this);
 }
});
function newLayer(){return new Terrain({tileSize:TILE,maxNativeZoom:NATIVE_MAX,minNativeZoom:NATIVE_MIN,minZoom:NATIVE_MIN,maxZoom:DISPLAY_MAX,keepBuffer:1,updateWhenIdle:false,updateInterval:100,updateWhenZooming:true,noWrap:true}).addTo(map);}
let terrain=newLayer();
// 0065: presentation-only border mask above ALL terrain panes, including
// the 0064 snapshot. Never clear or copy terrain because the border changes.
function worldBorderRects(size,a,b){
 const w=size.x,h=size.y,clamp=(v,max)=>Math.max(0,Math.min(max,v));
 const l=clamp(Math.min(a.x,b.x),w),r=clamp(Math.max(a.x,b.x),w),t=clamp(Math.min(a.y,b.y),h),d=clamp(Math.max(a.y,b.y),h);
 if(r<=l||d<=t)return [[0,0,w,h],[0,0,0,0],[0,0,0,0],[0,0,0,0]];
 return [[0,0,w,t],[0,d,w,h-d],[0,t,l,d-t],[r,t,w-r,d-t]];
}
let borderLayer=null,borderMasks=null,borderSignature='',activeBorder=null,borderDimension=null;
function positionWorldBorder(){
 if(!activeBorder||!borderMasks)return;
 const b=activeBorder,size=map.getSize(),origin=map.containerPointToLayerPoint([0,0]);
 const a=map.latLngToContainerPoint([-b.min_z,b.min_x]),c=map.latLngToContainerPoint([-b.max_z,b.max_x]);
 const rects=worldBorderRects(size,a,c);
 for(let i=0;i<4;i++){const [x,y,w,h]=rects[i],el=borderMasks[i];L.DomUtil.setPosition(el,origin.add(L.point(x,y)));el.style.width=w+'px';el.style.height=h+'px';}
}
function updateWorldBorder(){
 const b=latest?.dimensions?.find(d=>d.id===dim)?.world_border;
 const valid=b&&['min_x','min_z','max_x','max_z'].every(k=>Number.isFinite(b[k]))&&b.min_x<=b.max_x&&b.min_z<=b.max_z;
 const signature=JSON.stringify([dim,valid?b:null]);if(signature===borderSignature){positionWorldBorder();return;}
 // A previously filtered Z2 composition may have omitted exterior Z1 children.
 // Invalidate request identities on border changes, not their displayed pixels.
 if(borderDimension===dim){
  for(const job of terrain.indexJobs.values())job.controller.abort();terrain.indexJobs.clear();
  for(const item of terrain.cells.values()){cancel(item);if(item.version!==null)item.fallback=true;item.version=null;item.nativeVersion=null;item.rootOpaque=false;item.empty=false;item.retryAt=0;}
 }
 borderSignature=signature;borderDimension=dim;
 if(borderLayer){map.removeLayer(borderLayer);borderLayer=null;}
 if(borderMasks){for(const el of borderMasks)el.remove();borderMasks=null;}
 activeBorder=valid?b:null;if(!activeBorder)return;
 const pane=map.getPane('minedmap-border-mask')||map.createPane('minedmap-border-mask');pane.style.zIndex='350';pane.style.pointerEvents='none';
 borderMasks=Array.from({length:4},()=>{const el=document.createElement('div');Object.assign(el.style,{position:'absolute',background:'#303030',pointerEvents:'none'});pane.append(el);return el;});
 borderLayer=L.rectangle([[-b.min_z,b.min_x],[-b.max_z,b.max_x]],{color:'#ff3030',weight:2,opacity:1,fill:false,interactive:false,smoothFactor:0}).addTo(map);
 positionWorldBorder();
}
map.on('move zoom viewreset resize',positionWorldBorder);

// 0069: explicit share links; ordinary reloads still use configured defaults.
function parseSharedView(hash){
 const p=new URLSearchParams(hash.replace(/^#/,''));
 if(!['dim','x','z','zoom'].every(k=>p.getAll(k).length===1))return null;
 const dimension=p.get('dim'),x=parseCoordinate(p.get('x')),z=parseCoordinate(p.get('z')),raw=p.get('zoom');
 if(!['overworld','the_nether','the_end'].includes(dimension)||x===null||z===null||!/^\d(?:\.5)?$/.test(raw))return null;
 const zoom=Number(raw);if(zoom<0||zoom>9)return null;
 return {dimension,x,z,zoom};
}
function parseCoordinate(raw){
 if(typeof raw!=='string'||! /^[-+]?\d+$/.test(raw.trim()))return null;
 const n=Number(raw);return Number.isSafeInteger(n)&&Math.abs(n)<=30000000?n:null;
}
function sharedHash(dimension,x,z,zoom){return '#'+new URLSearchParams({dim:dimension,x:String(x),z:String(z),zoom:String(zoom)}).toString();}
function centerSharedView(v){
 if(!v||!enabledDimensions[dimensionIds.indexOf(v.dimension)])return false;
 initial=false;select(v.dimension);map.setView([-v.z,v.x],4-v.zoom,{animate:false});return true;
}
let pendingSharedView=parseSharedView(location.hash);
function applySharedView(){
 if(!latest||!latest.cache_ready)return;
 if(!preferencesReady){
  const shared=pendingSharedView;pendingSharedView=null;
  const v=startupView(shared,prefs,enabledDimensions);
  if(v)centerSharedView(v);
  if(shared&&!enabledDimensions[dimensionIds.indexOf(shared.dimension)])navigationMessage('This dimension is disabled.');
  preferencesReady=true;saveMapView();return;
 }
 if(!pendingSharedView)return;
 const v=pendingSharedView;pendingSharedView=null;
 if(!centerSharedView(v))navigationMessage('This dimension is disabled.');
}
function navigationMessage(message){document.getElementById('navigation-message').textContent=message;}
// 0066: browser initial view is independent of spawn and render priority.
function configuredView(settings,dimension,spawns){
 const i=['overworld','the_nether','the_end'].indexOf(dimension);
 const fixed=settings?.map_centers?.[i],spawn=spawns?.[i],z=settings?.map_zooms?.[i];
 const validCenter=c=>Array.isArray(c)&&c.length===2&&c.every(n=>Number.isInteger(n)&&Math.abs(n)<=30000000);
 const c=settings?.map_spawn?.[i]===true&&validCenter(spawn)?spawn:fixed;
 const valid=Array.isArray(c)&&c.length===2&&c.every(n=>Number.isInteger(n)&&Math.abs(n)<=30000000);
 return {center:valid?[-c[1],c[0]]:[0,0],zoom:Number.isInteger(z)&&z>=0&&z<=9?4-z:0};
}
function center(){if(!latest)return false;const v=configuredView(latest.interface,dim,latest.spawn_positions);map.setView(v.center,v.zoom,{animate:false});return true;}
function select(next){if(dim===next||!enabledDimensions[dimensionIds.indexOf(next)])return;views.set(dim,[map.getCenter(),map.getZoom()]);for(const item of terrain.cells.values())cancel(item);dim=next;map.removeLayer(terrain);terrain=newLayer();updateWorldBorder();document.querySelectorAll('[data-dim]').forEach(b=>b.classList.toggle('active',b.dataset.dim===dim));const old=views.get(dim);if(old)map.setView(...old);else if(!center())map.setView([0,0],0);initial=!old&&!latest;lastHover='';hover=null;document.getElementById('biome').textContent='Biome: —';document.getElementById('footer-dim').textContent=dim;updatePlayers(latest?.players||[]);update();}
document.querySelectorAll('[data-dim]').forEach(b=>b.onclick=()=>select(b.dataset.dim));document.getElementById('center').onclick=()=>center();
const coordinateForm=document.getElementById('coordinate-form');
coordinateForm.addEventListener('submit',e=>{
 e.preventDefault();if(!latest||!enabledDimensions[dimensionIds.indexOf(dim)])return;
 const x=parseCoordinate(document.getElementById('go-x').value),z=parseCoordinate(document.getElementById('go-z').value);
 if(x===null||z===null){navigationMessage('Enter integer X/Z between -30000000 and 30000000.');return;}
 initial=false;map.setView([-z,x],map.getZoom(),{animate:false});navigationMessage(`Centered at X ${x}, Z ${z}.`);
});
document.getElementById('copy-view-link').onclick=async()=>{
 if(!latest||!enabledDimensions[dimensionIds.indexOf(dim)])return;
 const c=map.getCenter(),x=Math.round(c.lng),z=Math.round(-c.lat),zoom=4-map.getZoom();
 if(parseCoordinate(String(x))===null||parseCoordinate(String(z))===null){navigationMessage('Map center is outside the supported coordinate range.');return;}
 const url=new URL(location.href);url.hash=sharedHash(dim,x,z,zoom);
 const field=document.getElementById('share-view-url');field.hidden=false;field.value=url.href;
 try{await navigator.clipboard.writeText(url.href);navigationMessage('Link copied.');}
 catch(e){field.focus();field.select();navigationMessage('Copy the selected link manually.');}
};
window.addEventListener('hashchange',()=>{pendingSharedView=parseSharedView(location.hash);applySharedView();});
const restoreCheck=document.getElementById('restore-last-view');restoreCheck.checked=prefs.restore;
restoreCheck.onchange=()=>{prefs.restore=restoreCheck.checked;savePreferences();if(preferencesReady)saveMapView();};
map.on('moveend zoomend',scheduleViewSave);
window.addEventListener('pagehide',saveMapView);
function face(skin){const c=document.createElement('canvas');c.width=c.height=8;c.className='player-head';const ctx=c.getContext('2d');ctx.fillStyle='#be906b';ctx.fillRect(0,0,8,8);ctx.fillStyle='#523923';ctx.fillRect(0,0,8,2);ctx.fillStyle='#fff';ctx.fillRect(1,4,2,1);ctx.fillRect(5,4,2,1);ctx.fillStyle='#38507b';ctx.fillRect(2,4,1,1);ctx.fillRect(5,4,1,1);ctx.fillStyle='#784b39';ctx.fillRect(3,6,2,1);if(typeof skin==='string'&&/^https:\/\/textures\.minecraft\.net\/texture\/[0-9a-f]{32,64}$/i.test(skin)){const img=new Image();img.referrerPolicy='no-referrer';img.onload=()=>{if(img.naturalWidth<64||img.naturalHeight<32)return;const s=img.naturalWidth/64;ctx.clearRect(0,0,8,8);ctx.imageSmoothingEnabled=false;ctx.drawImage(img,8*s,8*s,8*s,8*s,0,0,8,8);ctx.drawImage(img,40*s,8*s,8*s,8*s,0,0,8,8);};img.src=skin;}return c;}
function playerIcon(p){const box=document.createElement('div');box.className='player-marker';box.append(face(p.skin));const label=document.createElement('span');label.textContent=p.name;box.append(label);return L.divIcon({html:box,className:'player-icon',iconSize:[24,24],iconAnchor:[12,12]});}
let playerListSignature='';
function updatePlayers(players){const wanted=new Set();for(const p of players){if(p.dimension!==dim)continue;wanted.add(p.name);let m=markers.get(p.name);if(!m){m={marker:L.marker([-p.z,p.x],{icon:playerIcon(p),interactive:false,zIndexOffset:1000}).addTo(map),skin:p.skin};markers.set(p.name,m);}else{m.marker.setLatLng([-p.z,p.x]);if(m.skin!==p.skin){m.marker.setIcon(playerIcon(p));m.skin=p.skin;}}}for(const [name,m] of markers){if(!wanted.has(name)){map.removeLayer(m.marker);markers.delete(name);}}const signature=JSON.stringify([enabledDimensions,players.map(p=>[p.name,p.dimension,p.skin])]);if(signature===playerListSignature)return;playerListSignature=signature;const list=document.getElementById('players');list.replaceChildren();for(const p of players){if(!enabledDimensions[dimensionIds.indexOf(p.dimension)])continue;const b=document.createElement('button');b.className='player-row';b.append(face(p.skin),document.createTextNode(p.name));b.title=p.dimension;b.onclick=()=>{const q=latest?.players?.find(q=>q.name===p.name);if(q){select(q.dimension);map.setView([-q.z,q.x],3);}};list.append(b);}if(!players.length)list.textContent='No players online';}
map.on('mousemove',e=>{const x=Math.floor(e.latlng.lng),z=Math.floor(-e.latlng.lat);hover={x,z,dim};document.getElementById('coords').textContent=`X: ${x} Z: ${z}`;});
map.on('mouseout',()=>{hover=null;lastHover='';document.getElementById('biome').textContent='Biome: —';});
setInterval(async()=>{if(!hover||biomeBusy||latest?.interface?.show_biome===false||!enabledDimensions.some(Boolean))return;const h={...hover},key=`${h.dim}/${h.x}/${h.z}`;if(key===lastHover)return;biomeBusy=true;try{const b=await json(`/biome/${key}.json`);if(hover&&dim===h.dim&&hover.x===h.x&&hover.z===h.z){document.getElementById('biome').textContent='Biome: '+(b.biome||'not mapped');lastHover=b.biome?key:'';}}catch(e){}finally{biomeBusy=false;}},350);
let lastStatusAt=-Infinity,followupTimer=null;
function queueFollowup(){if(followupTimer!==null)return;followupTimer=setTimeout(()=>{followupTimer=null;update();},100);}
async function update(){if(busy){needsUpdate=true;return;}busy=true;try{let next=latest;if(performance.now()-lastStatusAt>=1000){lastStatusAt=performance.now();next=await json('/status.json');}if(!next)return;if(latest?.atlas_id&&next.atlas_id&&latest.atlas_id!==next.atlas_id){location.reload();return;}latest=next;if(latest.ui_version!=='0072')throw Error('Server/UI version mismatch');applyInterface(latest.interface);updateWorldBorder();document.getElementById('world').textContent=latest.world||'Waiting for world';for(const d of latest.dimensions){document.getElementById(d.id+'-count').textContent=d.count;const prev=dimensionCounts.get(d.id);if(latest.cache_ready&&prev>0&&d.count===0){forgetDimension(d.id);if(d.id===dim){terrain.dropZoomSnapshot();for(const item of terrain.cells.values())clearCell(item);}}if(latest.cache_ready)dimensionCounts.set(d.id,d.count);}if(initial&&center())initial=false;applySharedView();updatePlayers(latest.players||[]);const j=latest.offline||latest.last_offline;const levels=latest.zoom?.dimensions?.find(d=>d.id===dim)?.levels||[];status.textContent=`${latest.status} · Zoom ${4-map.getZoom()} (source ${4-terrain._tileZoom})`;if(j)status.textContent+=` · ${j.mode||'render'}: ${j.regions_done}/${j.regions_total} regions, ${j.rendered} rendered, ${j.skipped||0} skipped, ${j.errors} errors${j.result?' · '+j.result:''}`;status.textContent+=` · ${Number(latest.render_rate||0).toFixed(1)} chunks/s · ${latest.zoom?.queued||0} aggregates pending`;if(levels.length)status.textContent+=' · '+levels.map(l=>`Z${l.level}:${l.published}`).join(' / ');if(latest.cache_ready&&enabledDimensions.some(Boolean))await terrain.refresh(dim);}catch(e){status.textContent=`HTTP status unavailable: ${e}`;reportError('status/index',e);}finally{busy=false;if(needsUpdate){needsUpdate=false;queueFollowup();}}}
// Coalesce drag events; Leaflet creates new tiles during the grab.
map.on('dragend zoomstart',()=>{debugPress=false;});
let dragRefresh=null;map.on('move',()=>{if(dragRefresh!==null)return;dragRefresh=setTimeout(()=>{dragRefresh=null;if(latest?.cache_ready&&enabledDimensions.some(Boolean))terrain.refresh(dim).catch(e=>reportError('index dispatch',e));},50);});
map.on('moveend zoomend resize',()=>{if(dragRefresh!==null){clearTimeout(dragRefresh);dragRefresh=null;}if(latest?.cache_ready&&enabledDimensions.some(Boolean))terrain.refresh(dim).catch(e=>reportError('index dispatch',e));update();});light.onchange=()=>{prefs.light=light.checked;savePreferences();terrain.dropZoomSnapshot();for(const item of terrain.cells.values())clearCell(item);update();};update();setInterval(update,1000);

// 0072: authenticated text chat; keep credentials out of the preference cookie and URLs.
const chatOption=document.getElementById('chat-option'),chatCheck=document.getElementById('show-chat-prompt');
const chatPanel=document.getElementById('web-chat'),chatLog=document.getElementById('chat-log');
const chatLink=document.getElementById('chat-link-form'),chatKey=document.getElementById('chat-key');
const chatForm=document.getElementById('chat-send-form'),chatInput=document.getElementById('chat-message');
const chatStatus=document.getElementById('chat-status');
let chatToken='',chatRecognized=false,chatAuthenticated=false,chatBusy=false,chatSending=false,chatSignature='';
try{chatToken=sessionStorage.getItem('minedmap.chat.token')||'';}catch(e){}
if(!/^[a-f0-9]{64}$/.test(chatToken))chatToken='';
chatCheck.checked=prefs.chat;
function chatVisibility(){chatOption.hidden=!chatRecognized;chatPanel.hidden=!chatRecognized||!prefs.chat;chatLink.hidden=chatAuthenticated;chatForm.hidden=!chatAuthenticated;}
function setChatToken(v){chatToken=v;try{if(v)sessionStorage.setItem('minedmap.chat.token',v);else sessionStorage.removeItem('minedmap.chat.token');}catch(e){}}
function chatHeaders(){return chatToken?{Authorization:'Bearer '+chatToken}:{};}
function paintChat(messages){
 const sig=JSON.stringify(messages);if(sig===chatSignature)return;chatSignature=sig;
 const atBottom=chatLog.scrollHeight-chatLog.scrollTop-chatLog.clientHeight<30;
 chatLog.replaceChildren();for(const m of messages.slice(-100)){
  const line=document.createElement('div');line.textContent=`[${m.source==='web'?'Web':'Minecraft'}] ${m.name}: ${m.text}`;chatLog.append(line);
 }
 if(atBottom)chatLog.scrollTop=chatLog.scrollHeight;
}
async function pollChat(){
 if(chatBusy)return;chatBusy=true;const token=chatToken;
 try{
  const v=await httpRead('/chat.json','json',undefined,HTTP_TIMEOUT,{headers:chatHeaders()});
  if(token!==chatToken)return;
  chatRecognized=v.recognized===true;chatAuthenticated=chatRecognized&&v.authenticated===true;
  if(!chatAuthenticated){paintChat([]);if(token&&chatRecognized){setChatToken('');chatStatus.textContent='Key invalid or expired. Use /mmchatlink in game.';}}
  else{paintChat(Array.isArray(v.messages)?v.messages:[]);chatStatus.textContent='Connected as '+v.name;}
 }catch(e){chatRecognized=false;chatAuthenticated=false;paintChat([]);}
 finally{chatBusy=false;chatVisibility();}
}
chatCheck.onchange=()=>{prefs.chat=chatCheck.checked;savePreferences();chatVisibility();};
chatLink.addEventListener('submit',e=>{e.preventDefault();const key=chatKey.value.trim();chatKey.value='';if(!/^[a-f0-9]{64}$/.test(key)){chatStatus.textContent='Invalid key.';return;}setChatToken(key);pollChat();});
chatForm.addEventListener('submit',async e=>{
 e.preventDefault();if(!chatAuthenticated||chatSending)return;
 const message=chatInput.value.trim();if(!message||message.startsWith('/')){chatStatus.textContent='Only text messages are accepted.';return;}
 chatSending=true;try{await httpRead('/chat/send','json',undefined,HTTP_TIMEOUT,{method:'POST',headers:{...chatHeaders(),'Content-Type':'text/plain'},body:message});chatInput.value='';pollChat();}catch(e){chatStatus.textContent='Message not sent: '+e.message;}finally{chatSending=false;}
});
chatVisibility();pollChat();setInterval(pollChat,2000);

window.__minedmapReady0072=true;
