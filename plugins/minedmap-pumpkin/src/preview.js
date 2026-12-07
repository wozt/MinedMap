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
drawerTab.onclick=()=>{drawer.classList.toggle('open');drawerTab.setAttribute('aria-expanded',String(drawer.classList.contains('open')));};
drawer.onmouseleave=()=>{drawer.classList.remove('open');drawerTab.setAttribute('aria-expanded','false');if(drawer.contains(document.activeElement))document.activeElement.blur();};
function applyInterface(v){if(!v)return;
 enabledDimensions=v.show_dimensions.map(Boolean);const any=enabledDimensions.some(Boolean);
 for(const b of document.querySelectorAll('[data-dim]'))b.hidden=!enabledDimensions[dimensionIds.indexOf(b.dataset.dim)];
 document.getElementById('no-dimensions').hidden=any;
 if(any&&!enabledDimensions[dimensionIds.indexOf(dim)])select(dimensionIds[enabledDimensions.indexOf(true)]);
 if(!any)for(const item of terrain.cells.values())cancel(item);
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
function captureTransition(layer,center){const range=layer._pxBoundsToTileRange(layer._getTiledPixelBounds(center));const sources=[];for(const item of layer.cells.values()){if(item.c.z!==layer._tileZoom||!range.contains(L.point(item.c.x,item.c.y))||(!item.version&&!item.fallback)||!item.canvas.width)continue;const canvas=document.createElement('canvas');canvas.width=canvas.height=TILE;canvas.getContext('2d').drawImage(item.canvas,0,0);sources.push({c:item.c,canvas});}return sources;}
function releaseTransition(sources){for(const item of sources){item.canvas.width=0;item.canvas.height=0;}}

// 0049: visible canvases own their pixels; no decoded bitmap cache.
let z1Worker=null,z1Init=null,z1Seq=0;const z1Waiting=new Map();
function workerCall(data){return new Promise((resolve,reject)=>{const id=++z1Seq;const timer=setTimeout(()=>{z1Waiting.delete(id);reject(Error('worker timeout'));},15000);z1Waiting.set(id,{resolve,reject,timer});z1Worker.postMessage({...data,id},[data.bytes]);});}
async function initZ1(){if(!z1Init){z1Init=(async()=>{z1Worker=new Worker('/z1-worker.js');z1Worker.onmessage=e=>{const p=z1Waiting.get(e.data.id);if(!p)return;z1Waiting.delete(e.data.id);clearTimeout(p.timer);e.data.error?p.reject(Error(e.data.error)):p.resolve(e.data.result);};const r=await fetch('/z1-atlas.bin',{cache:'no-store'});if(!r.ok)throw Error(r.status);await workerCall({init:true,bytes:await r.arrayBuffer()});})().catch(e=>{z1Worker?.terminate();z1Worker=null;z1Init=null;throw e;});}return z1Init;}
function parseTile(url){const u=new URL(url,location.origin);const m=u.pathname.match(/^\/zoom-tile\/([^/]+)\/(\d+)\/(-?\d+)\/(-?\d+)\/([^/]+)$/);if(!m)return null;return {dim:m[1],level:Number(m[2]),x:Number(m[3]),z:Number(m[4]),kind:m[5],key:u.pathname+u.search};}
async function z1Bitmap(url,signal){await initZ1();const response=await fetch(url,{signal,cache:'no-store'});if(!response.ok)throw Error(response.status);const raw=await workerCall({bytes:await response.arrayBuffer()});if(signal.aborted)throw Error('obsolete');const bitmap=await createImageBitmap(new ImageData(new Uint8ClampedArray(raw),512,512));return bitmap;}
async function composeLevel(parsed,signal){const factor=1<<(parsed.level-1);const canvas=(typeof OffscreenCanvas!=='undefined')?new OffscreenCanvas(512,512):Object.assign(document.createElement('canvas'),{width:512,height:512});canvas.width=512;canvas.height=512;const ctx=canvas.getContext('2d',{alpha:true});ctx.imageSmoothingEnabled=false;ctx.clearRect(0,0,512,512);const childSize=512/factor;for(let dz=0;dz<factor;dz++)for(let dx=0;dx<factor;dx++){const cx=parsed.x*factor+dx,cz=parsed.z*factor+dz;const child=`/zoom-tile/${parsed.dim}/1/${cx}/${cz}/blocks.bin`;if(signal.aborted)throw Error("obsolete");try{const bmp=await z1Bitmap(child,signal);try{ctx.drawImage(bmp,dx*childSize,dz*childSize,childSize,childSize);}finally{bmp.close();}}catch(e){if(signal.aborted||e.message!=="404")throw e;}}if(signal.aborted)throw Error('obsolete');const out=await createImageBitmap(canvas);return out;}
async function browserBitmap(url,signal){const parsed=parseTile(url);if(!parsed)throw Error('unparsed tile');if(parsed.level===1&&parsed.kind==='blocks.bin')return z1Bitmap(url,signal);if(parsed.level===2&&parsed.kind==='map.webp')return composeLevel(parsed,signal);const response=await fetch(url,{signal,cache:'no-store'});if(!response.ok)throw Error(response.status);return createImageBitmap(await response.blob());}

const jobs=[];let active=0;
function pump(){while(active<8&&jobs.length){const j=jobs.shift();if(j.signal.aborted){j.reject(Error('obsolete'));continue;}active++;browserBitmap(j.url,j.signal).then(j.resolve,j.reject).finally(()=>{active--;pump();});}}
function fetchTile(url,signal){return new Promise((resolve,reject)=>{jobs.push({url,signal,resolve,reject});pump();});}
function cancel(item){item.controller?.abort();item.controller=null;item.pending=null;}
// 0053: fill absent native tiles using a sparse cover of published descendants.
// This is not a cache: the visible canvas owns the result and all bitmaps are closed.
function fallbackRect(level,c,childLevel,x,z){const factor=2**(level-childLevel),side=TILE/factor;return [(x-c.x*factor)*side,(z-c.y*factor)*side,side,side];}
function requestFallback(layer,item,d,lit){
 const {c,canvas}=item,level=4-c.z;
 if(level<=1||item.pending!==null)return;
 const controller=new AbortController(),signal=controller.signal;
 item.controller=controller;item.pending='fallback';
 const valid=()=>!signal.aborted&&terrain===layer&&dim===d&&light.checked===lit&&layer.cells.get(layer.key(c))===item&&item.controller===controller&&layer._tileZoom===c.z&&layer.isVisible(c);
 const timer=setTimeout(()=>controller.abort(),30000);
 (async()=>{let scratch=null;try{
  const res=await fetch(`/zoom-fallback/${d}/${level}/${c.x}/${c.y}.json`,{signal,cache:'no-store'});if(!res.ok)throw Error(res.status);
  const data=await res.json();if(!valid())return;
  const signature=JSON.stringify([lit,data.tiles]);if(item.fallbackKey===signature)return;
  if(!data.tiles.length)return;
  scratch=document.createElement('canvas');scratch.width=scratch.height=TILE;
  const ctx=scratch.getContext('2d');ctx.imageSmoothingEnabled=false;
  for(const [l,x,z,rev] of data.tiles){
   if(!valid())return;const rect=fallbackRect(level,c,l,x,z),base=`/zoom-tile/${d}/${l}/${x}/${z}`;let a=null,b=null;
   try{
    a=await fetchTile(`${base}/${l===1?'blocks.bin':'map.webp'}?v=0053-${rev}`,signal);
    if(lit)b=await fetchTile(`${base}/light.webp?v=0053-${rev}`,signal);
    if(!valid())return;
    ctx.drawImage(a,...rect);if(b){ctx.globalAlpha=.75;ctx.drawImage(b,...rect);ctx.globalAlpha=1;}
    // Publish progressively, retaining visible transition pixels in not-yet-filled quadrants.
    const dest=canvas.getContext('2d');dest.imageSmoothingEnabled=false;dest.clearRect(...rect);dest.drawImage(scratch,...rect,...rect);item.fallback=true;item.version=null;
   }finally{a?.close();b?.close();}
  }
  if(valid()){const dest=canvas.getContext('2d');dest.clearRect(0,0,TILE,TILE);dest.drawImage(scratch,0,0);item.fallback=true;item.version=null;item.fallbackKey=signature;}
 }catch(e){}finally{clearTimeout(timer);if(scratch){scratch.width=0;scratch.height=0;}if(item.controller===controller){item.pending=null;item.controller=null;}}})();
}
function requestCell(layer,item,d,lit,revision){const {c,canvas}=item,level=4-c.z,version=`${revision}/${lit}`;if(item.version===version||item.pending===version)return;cancel(item);const controller=new AbortController();item.controller=controller;item.pending=version;const signal=controller.signal;const valid=()=>!signal.aborted&&terrain===layer&&dim===d&&light.checked===lit&&layer.cells.get(layer.key(c))===item&&item.pending===version&&layer._tileZoom===c.z&&layer.isVisible(c);const base=`/zoom-tile/${d}/${level}/${c.x}/${c.y}`;
 const timer=setTimeout(()=>controller.abort(),15000);let a=null,b=null;(async()=>{try{a=await fetchTile(`${base}/${level===1?"blocks.bin":"map.webp"}?v=0053-${revision}`,signal);if(lit)b=await fetchTile(`${base}/light.webp?v=0053-${revision}`,signal);if(!valid())return;const ctx=canvas.getContext('2d');ctx.imageSmoothingEnabled=false;ctx.clearRect(0,0,TILE,TILE);ctx.drawImage(a,0,0);if(b){ctx.globalAlpha=.75;ctx.drawImage(b,0,0,TILE,TILE);ctx.globalAlpha=1;}item.version=version;item.fallback=false;item.fallbackKey=null;}catch(e){}finally{clearTimeout(timer);a?.close();b?.close();if(item.controller===controller){item.pending=null;item.controller=null;}}})();}
const dimensionCounts=new Map();
const Terrain=L.GridLayer.extend({
 initialize(options){L.GridLayer.prototype.initialize.call(this,options);this.cells=new Map();this.on('tileunload',e=>{const k=this.key(e.coords),item=this.cells.get(k);if(item?.canvas===e.tile){cancel(item);item.canvas.width=0;item.canvas.height=0;this.cells.delete(k);}});},
 getEvents(){const e=L.GridLayer.prototype.getEvents.call(this);delete e.viewprereset;return e;},
 // Leaflet normally rounds at .5, which would switch the physical source on the first notch.
 // Pin the tile grid to its previous integer at half steps; transform it at the actual zoom.
 _setView(center,zoom,noPrune,noUpdate){const z=nativeZoom(zoom,this._tileZoom);const sources=Number.isInteger(this._tileZoom)&&z!==this._tileZoom?captureTransition(this,center):[];this.transition=sources;try{L.GridLayer.prototype._setView.call(this,center,z,noPrune,noUpdate);this._setZoomTransforms(center,zoom);if(sources.length){for(const item of this.cells.values()){if(item.c.z===z&&!item.version&&!item.fallback)item.fallback=paintTransition(sources,item.c,item.canvas);}}}finally{this.transition=null;releaseTransition(sources);}},
 key(c){return `${c.z}/${c.x}/${c.y}`;},
 isVisible(c){return c.z===this._tileZoom&&this._pxBoundsToTileRange(this._getTiledPixelBounds(map.getCenter())).contains(L.point(c.x,c.y));},
 createTile(c){const canvas=document.createElement('canvas');canvas.width=canvas.height=TILE;canvas.style.imageRendering='pixelated';const fallback=paintTransition(this.transition||[],c,canvas);this.cells.set(this.key(c),{canvas,c,version:null,pending:null,controller:null,fallback,fallbackKey:null});return canvas;},
 async refresh(dimension){const z=this._tileZoom;if(!Number.isInteger(z))return;const range=this._pxBoundsToTileRange(this._getTiledPixelBounds(map.getCenter()));const cells=[...this.cells.values()].filter(v=>v.c.z===z&&range.contains(L.point(v.c.x,v.c.y)));const visible=new Set(cells);for(const item of this.cells.values())if(!visible.has(item)){cancel(item);item.canvas.getContext("2d").clearRect(0,0,TILE,TILE);item.version=null;item.fallback=false;item.fallbackKey=null;}if(!cells.length)return;const level=4-z;
  const xs=cells.map(v=>v.c.x),zs=cells.map(v=>v.c.y);const data=await json(`/zoom-index/${dimension}/${level}/${Math.min(...xs)}/${Math.min(...zs)}/${Math.max(...xs)}/${Math.max(...zs)}.json`);
  if(this!==terrain||dimension!==dim||z!==this._tileZoom)return;
  const versions=new Map(data.tiles.map(([x,z,r])=>[`${x}/${z}`,r]));const lit=light.checked;for(const item of cells){const {c,canvas}=item;if(this.cells.get(this.key(c))!==item||!this.isVisible(c))continue;const r=versions.get(`${c.x}/${c.y}`);if(r){requestCell(this,item,dimension,lit,r);continue;}if(item.pending!==null&&item.pending!=='fallback')cancel(item);if(level>1){requestFallback(this,item,dimension,lit);}else if(!item.fallback){canvas.getContext('2d').clearRect(0,0,TILE,TILE);item.version=null;}}
 }
});
function newLayer(){return new Terrain({tileSize:TILE,maxNativeZoom:NATIVE_MAX,minNativeZoom:NATIVE_MIN,minZoom:NATIVE_MIN,maxZoom:DISPLAY_MAX,keepBuffer:0,updateWhenIdle:false,updateInterval:100,updateWhenZooming:true,noWrap:true}).addTo(map);}
let terrain=newLayer();
function center(){const d=latest?.dimensions?.find(d=>d.id===dim);if(d?.center){map.setView([-d.center[1]*16-8,d.center[0]*16+8],0,{animate:false});return true;}return false;}
function select(next){if(dim===next||!enabledDimensions[dimensionIds.indexOf(next)])return;views.set(dim,[map.getCenter(),map.getZoom()]);for(const item of terrain.cells.values())cancel(item);dim=next;map.removeLayer(terrain);terrain=newLayer();document.querySelectorAll('[data-dim]').forEach(b=>b.classList.toggle('active',b.dataset.dim===dim));const old=views.get(dim);if(old)map.setView(...old);else if(!center())map.setView([0,0],0);initial=!old&&!latest?.dimensions?.find(d=>d.id===dim)?.center;lastHover='';hover=null;document.getElementById('biome').textContent='Biome: —';document.getElementById('footer-dim').textContent=dim;updatePlayers(latest?.players||[]);update();}
document.querySelectorAll('[data-dim]').forEach(b=>b.onclick=()=>select(b.dataset.dim));document.getElementById('center').onclick=()=>center();
function face(skin){const c=document.createElement('canvas');c.width=c.height=8;c.className='player-head';const ctx=c.getContext('2d');ctx.fillStyle='#be906b';ctx.fillRect(0,0,8,8);ctx.fillStyle='#523923';ctx.fillRect(0,0,8,2);ctx.fillStyle='#fff';ctx.fillRect(1,4,2,1);ctx.fillRect(5,4,2,1);ctx.fillStyle='#38507b';ctx.fillRect(2,4,1,1);ctx.fillRect(5,4,1,1);ctx.fillStyle='#784b39';ctx.fillRect(3,6,2,1);if(typeof skin==='string'&&/^https:\/\/textures\.minecraft\.net\/texture\/[0-9a-f]{32,64}$/i.test(skin)){const img=new Image();img.referrerPolicy='no-referrer';img.onload=()=>{if(img.naturalWidth<64||img.naturalHeight<32)return;const s=img.naturalWidth/64;ctx.clearRect(0,0,8,8);ctx.imageSmoothingEnabled=false;ctx.drawImage(img,8*s,8*s,8*s,8*s,0,0,8,8);ctx.drawImage(img,40*s,8*s,8*s,8*s,0,0,8,8);};img.src=skin;}return c;}
function playerIcon(p){const box=document.createElement('div');box.className='player-marker';box.append(face(p.skin));const label=document.createElement('span');label.textContent=p.name;box.append(label);return L.divIcon({html:box,className:'player-icon',iconSize:[24,24],iconAnchor:[12,12]});}
let playerListSignature='';
function updatePlayers(players){const wanted=new Set();for(const p of players){if(p.dimension!==dim)continue;wanted.add(p.name);let m=markers.get(p.name);if(!m){m={marker:L.marker([-p.z,p.x],{icon:playerIcon(p),interactive:false,zIndexOffset:1000}).addTo(map),skin:p.skin};markers.set(p.name,m);}else{m.marker.setLatLng([-p.z,p.x]);if(m.skin!==p.skin){m.marker.setIcon(playerIcon(p));m.skin=p.skin;}}}for(const [name,m] of markers){if(!wanted.has(name)){map.removeLayer(m.marker);markers.delete(name);}}const signature=JSON.stringify([enabledDimensions,players.map(p=>[p.name,p.dimension,p.skin])]);if(signature===playerListSignature)return;playerListSignature=signature;const list=document.getElementById('players');list.replaceChildren();for(const p of players){if(!enabledDimensions[dimensionIds.indexOf(p.dimension)])continue;const b=document.createElement('button');b.className='player-row';b.append(face(p.skin),document.createTextNode(p.name));b.title=p.dimension;b.onclick=()=>{const q=latest?.players?.find(q=>q.name===p.name);if(q){select(q.dimension);map.setView([-q.z,q.x],3);}};list.append(b);}if(!players.length)list.textContent='No players online';}
map.on('mousemove',e=>{const x=Math.floor(e.latlng.lng),z=Math.floor(-e.latlng.lat);hover={x,z,dim};document.getElementById('coords').textContent=`X: ${x} Z: ${z}`;});
map.on('mouseout',()=>{hover=null;lastHover='';document.getElementById('biome').textContent='Biome: —';});
setInterval(async()=>{if(!hover||biomeBusy||latest?.interface?.show_biome===false||!enabledDimensions.some(Boolean))return;const h={...hover},key=`${h.dim}/${h.x}/${h.z}`;if(key===lastHover)return;biomeBusy=true;try{const b=await json(`/biome/${key}.json`);if(hover&&dim===h.dim&&hover.x===h.x&&hover.z===h.z){document.getElementById('biome').textContent='Biome: '+(b.biome||'not mapped');lastHover=b.biome?key:'';}}catch(e){}finally{biomeBusy=false;}},350);
async function update(){if(busy){needsUpdate=true;return;}busy=true;try{const next=await json('/status.json');if(latest?.atlas_id&&next.atlas_id&&latest.atlas_id!==next.atlas_id){location.reload();return;}latest=next;if(latest.ui_version!=='0054')throw Error('Server/UI version mismatch');applyInterface(latest.interface);document.getElementById('world').textContent=latest.world||'Waiting for world';for(const d of latest.dimensions){document.getElementById(d.id+'-count').textContent=d.count;const prev=dimensionCounts.get(d.id);if(latest.cache_ready&&prev>0&&d.count===0){forgetDimension(d.id);if(d.id===dim)for(const item of terrain.cells.values()){cancel(item);item.canvas.getContext('2d').clearRect(0,0,TILE,TILE);item.version=null;item.fallback=false;item.fallbackKey=null;}}if(latest.cache_ready)dimensionCounts.set(d.id,d.count);}if(initial&&latest.cache_ready&&center())initial=false;updatePlayers(latest.players||[]);const j=latest.offline||latest.last_offline;const levels=latest.zoom?.dimensions?.find(d=>d.id===dim)?.levels||[];status.textContent=`${latest.status} · Zoom ${4-map.getZoom()} (source ${4-terrain._tileZoom})`;if(j)status.textContent+=` · ${j.mode||'render'}: ${j.regions_done}/${j.regions_total} regions, ${j.rendered} rendered, ${j.skipped||0} skipped, ${j.errors} errors${j.result?' · '+j.result:''}`;status.textContent+=` · ${Number(latest.render_rate||0).toFixed(1)} chunks/s · ${latest.zoom?.queued||0} aggregates pending`;if(levels.length)status.textContent+=' · '+levels.map(l=>`Z${l.level}:${l.published}`).join(' / ');if(latest.cache_ready&&enabledDimensions.some(Boolean))await terrain.refresh(dim);}catch(e){status.textContent=`HTTP status unavailable: ${e}`;}finally{busy=false;if(needsUpdate){needsUpdate=false;queueMicrotask(update);}}}
// Coalesce drag events; Leaflet creates new tiles during the grab.
let dragRefresh=null;map.on('move',()=>{if(dragRefresh!==null)return;dragRefresh=setTimeout(()=>{dragRefresh=null;update();},100);});
map.on('moveend zoomend resize',()=>{if(dragRefresh!==null){clearTimeout(dragRefresh);dragRefresh=null;}update();});light.onchange=()=>{for(const item of terrain.cells.values()){cancel(item);item.version=null;item.fallback=false;item.fallbackKey=null;}update();};update();setInterval(update,1000);
