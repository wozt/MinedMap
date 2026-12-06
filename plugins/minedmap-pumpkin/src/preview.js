'use strict';
const map=L.map('map',{crs:L.CRS.Simple,minZoom:-6,maxZoom:7,zoomSnap:1,fadeAnimation:false,attributionControl:false}).setView([0,0],0);
const views=new Map(), markers=new Map();let dim='overworld',latest=null,initial=true,busy=false,hover=null,lastHover='',biomeBusy=false;
const status=document.getElementById('status'),light=document.getElementById('light');
async function json(path){const r=await fetch(path,{cache:'no-store'});if(!r.ok)throw Error(r.status);return r.json();}
// Keep only fully downloaded tiles. A new zoom cell can paint any intersecting
// old cell immediately, then replace it atomically when its own PNG arrives.
const history=new Map(), HISTORY_LIMIT=128;
function historyKey(d,lit,c){return `${d}/${lit}/${c.z}/${c.x}/${c.y}`;}
function remember(d,lit,c,canvas){const key=historyKey(d,lit,c);const copy=document.createElement('canvas');copy.width=copy.height=256;copy.getContext('2d').drawImage(canvas,0,0);history.delete(key);history.set(key,{d,lit,c:{x:c.x,y:c.y,z:c.z},canvas:copy});while(history.size>HISTORY_LIMIT)history.delete(history.keys().next().value);}
function paintFallback(d,lit,c,canvas){const ctx=canvas.getContext('2d');ctx.imageSmoothingEnabled=false;const scale=2**c.z;const candidates=[...history.values()].filter(v=>v.d===d&&v.lit===lit).sort((a,b)=>a.c.z-b.c.z);for(const v of candidates){const ratio=scale/(2**v.c.z);const x=(v.c.x*ratio-c.x)*256,y=(v.c.y*ratio-c.y)*256,w=256*ratio;const left=Math.max(0,x),top=Math.max(0,y),right=Math.min(256,x+w),bottom=Math.min(256,y+w);if(right<=left||bottom<=top)continue;ctx.drawImage(v.canvas,(left-x)/ratio,(top-y)/ratio,(right-left)/ratio,(bottom-top)/ratio,left,top,right-left,bottom-top);}}
function forgetDimension(d){for(const [k,v] of history)if(v.d===d)history.delete(k);}

const fallbackJobs=[];let fallbackActive=0;
function pumpFallback(){while(fallbackActive<4&&fallbackJobs.length){fallbackActive++;fallbackJobs.shift()();}}
function fallbackFetch(url,valid){return new Promise((resolve,reject)=>{fallbackJobs.push(()=>{const finish=()=>{fallbackActive--;pumpFallback();};if(!valid()){reject(Error('obsolete'));finish();return;}const img=new Image();img.onload=()=>{resolve(img);finish();};img.onerror=()=>{reject(Error('tile unavailable'));finish();};img.src=url;});pumpFallback();});}
async function chunkFallback(layer,item,d,level,lit){
 if(item.fallbackBusy||item.version||item.pending||level>2)return;
 const now=Date.now();if(now-(item.fallbackAt||0)<10000)return;item.fallbackAt=now;item.fallbackBusy=true;
 const {c,canvas}=item,n=4*2**level,x0=c.x*n,z0=c.y*n,pixels=256/n;
 const valid=()=>terrain===layer&&dim===d&&light.checked===lit&&layer.cells.get(layer.key(c))===item&&!item.version&&!item.pending;
 try{const data=await json(`/index/${d}/${x0}/${z0}/${x0+n-1}/${z0+n-1}.json`);if(!valid())return;
 const ctx=canvas.getContext('2d');ctx.imageSmoothingEnabled=false;
 for(const [x,z,r] of data.tiles){if(!valid())break;const key=`${x}/${z}/${r}/${lit}`;item.fallbackDone??=new Set();if(item.fallbackDone.has(key))continue;
 try{const base=`/tile/${d}/${x}/${z}`;const a=await fallbackFetch(`${base}/map.png?v=${r}`,valid);const b=lit?await fallbackFetch(`${base}/light.png?v=${r}`,valid):null;if(!valid())break;
 const dx=(x-x0)*pixels,dz=(z-z0)*pixels;ctx.clearRect(dx,dz,pixels,pixels);ctx.drawImage(a,dx,dz,pixels,pixels);if(b){ctx.globalAlpha=.75;ctx.drawImage(b,dx,dz,pixels,pixels);ctx.globalAlpha=1;}item.fallbackDone.add(key);
 }catch(e){if(!valid())break;}}
 }catch(e){}finally{item.fallbackBusy=false;}
}

const dimensionCounts=new Map();
const Terrain=L.GridLayer.extend({
 initialize(options){L.GridLayer.prototype.initialize.call(this,options);this.cells=new Map();this.on('tileunload',e=>{const k=this.key(e.coords);if(this.cells.get(k)?.canvas===e.tile)this.cells.delete(k);});},
 key(c){return `${c.z}/${c.x}/${c.y}`;},
 createTile(c){const canvas=document.createElement('canvas');canvas.width=canvas.height=256;canvas.style.imageRendering='pixelated';paintFallback(dim,light.checked,c,canvas);this.cells.set(this.key(c),{canvas,c,version:null,pending:null});return canvas;},
 async refresh(dimension){const z=Math.min(2,map.getZoom()),level=2-z;const cells=[...this.cells.values()].filter(v=>v.c.z===z);if(!cells.length)return 0;
  const xs=cells.map(v=>v.c.x),zs=cells.map(v=>v.c.y);const data=await json(`/zoom-index/${dimension}/${level}/${Math.min(...xs)}/${Math.min(...zs)}/${Math.max(...xs)}/${Math.max(...zs)}.json`);
  if(this!==terrain||dimension!==dim||z!==Math.min(2,map.getZoom()))return 0;
  const versions=new Map(data.tiles.map(([x,z,r])=>[`${x}/${z}`,r]));const absent=new Set((data.absent||[]).map(([x,z])=>`${x}/${z}`));const lit=light.checked;let started=0;
  for(const item of cells){const {c,canvas}=item;const r=versions.get(`${c.x}/${c.y}`);const version=r?`${r}/${lit}`:null;if(!r){if(!absent.has(`${c.x}/${c.y}`)&&level<=2)void chunkFallback(this,item,dimension,level,lit);if(absent.has(`${c.x}/${c.y}`)){canvas.getContext('2d').clearRect(0,0,256,256);history.delete(historyKey(dimension,lit,c));item.version=null;item.pending=null;item.fallbackDone?.clear();}continue;}if(item.version===version||item.pending===version||started>=8)continue;started++;item.pending=version;const base=`/zoom-tile/${dimension}/${level}/${c.x}/${c.y}`;
   const load=kind=>new Promise((resolve,reject)=>{const img=new Image();img.onload=()=>resolve(img);img.onerror=reject;img.src=`${base}/${kind}.png?v=${r}`;});
   Promise.all([load('map'),lit?load('light'):Promise.resolve(null)]).then(([a,b])=>{if(terrain!==this||this.cells.get(this.key(c))!==item||item.pending!==version||light.checked!==lit)return;const ctx=canvas.getContext('2d');ctx.clearRect(0,0,256,256);ctx.drawImage(a,0,0);if(b){ctx.globalAlpha=.75;ctx.drawImage(b,0,0);ctx.globalAlpha=1;}item.version=version;remember(dimension,lit,c,canvas);}).catch(()=>{}).finally(()=>{if(item.pending===version)item.pending=null;});
  }return data.pending;
 }
});
function newLayer(){return new Terrain({tileSize:256,maxNativeZoom:2,minNativeZoom:-6,minZoom:-6,maxZoom:7,keepBuffer:2,updateWhenIdle:true,noWrap:true}).addTo(map);}
let terrain=newLayer();
function center(){const d=latest?.dimensions?.find(d=>d.id===dim);if(d?.center){map.setView([-d.center[1]*16-8,d.center[0]*16+8],0);return true;}return false;}
function select(next){if(dim===next)return;views.set(dim,[map.getCenter(),map.getZoom()]);dim=next;map.removeLayer(terrain);terrain=newLayer();document.querySelectorAll('[data-dim]').forEach(b=>b.classList.toggle('active',b.dataset.dim===dim));const old=views.get(dim);if(old)map.setView(...old);else if(!center())map.setView([0,0],0);initial=!old&&!latest?.dimensions?.find(d=>d.id===dim)?.center;lastHover='';hover=null;document.getElementById('biome').textContent='Biome: —';document.getElementById('footer-dim').textContent=dim;updatePlayers(latest?.players||[]);}
document.querySelectorAll('[data-dim]').forEach(b=>b.onclick=()=>select(b.dataset.dim));document.getElementById('center').onclick=()=>center();
function face(skin){const c=document.createElement('canvas');c.width=c.height=8;c.className='player-head';const ctx=c.getContext('2d');ctx.fillStyle='#be906b';ctx.fillRect(0,0,8,8);ctx.fillStyle='#523923';ctx.fillRect(0,0,8,2);ctx.fillStyle='#fff';ctx.fillRect(1,4,2,1);ctx.fillRect(5,4,2,1);ctx.fillStyle='#38507b';ctx.fillRect(2,4,1,1);ctx.fillRect(5,4,1,1);ctx.fillStyle='#784b39';ctx.fillRect(3,6,2,1);
 if(typeof skin==='string'&&/^https:\/\/textures\.minecraft\.net\/texture\/[0-9a-f]{32,64}$/i.test(skin)){const img=new Image();img.referrerPolicy='no-referrer';img.onload=()=>{if(img.naturalWidth<64||img.naturalHeight<32)return;const s=img.naturalWidth/64;ctx.clearRect(0,0,8,8);ctx.imageSmoothingEnabled=false;ctx.drawImage(img,8*s,8*s,8*s,8*s,0,0,8,8);ctx.drawImage(img,40*s,8*s,8*s,8*s,0,0,8,8);};img.src=skin;}return c;}
function playerIcon(p){const box=document.createElement('div');box.className='player-marker';box.append(face(p.skin));const label=document.createElement('span');label.textContent=p.name;box.append(label);return L.divIcon({html:box,className:'player-icon',iconSize:[24,24],iconAnchor:[12,12]});}
let playerListSignature='';
function updatePlayers(players){const wanted=new Set();for(const p of players){if(p.dimension!==dim)continue;wanted.add(p.name);let m=markers.get(p.name);if(!m){m={marker:L.marker([-p.z,p.x],{icon:playerIcon(p),interactive:false,zIndexOffset:1000}).addTo(map),skin:p.skin};markers.set(p.name,m);}else{m.marker.setLatLng([-p.z,p.x]);if(m.skin!==p.skin){m.marker.setIcon(playerIcon(p));m.skin=p.skin;}}}for(const [name,m] of markers){if(!wanted.has(name)){map.removeLayer(m.marker);markers.delete(name);}}
 const signature=JSON.stringify(players.map(p=>[p.name,p.dimension,p.skin]));if(signature===playerListSignature)return;playerListSignature=signature;const list=document.getElementById('players');list.replaceChildren();for(const p of players){const b=document.createElement('button');b.className='player-row';b.append(face(p.skin),document.createTextNode(p.name));b.title=p.dimension;b.onclick=()=>{const q=latest?.players?.find(q=>q.name===p.name);if(q){select(q.dimension);map.setView([-q.z,q.x],2);}};list.append(b);}if(!players.length)list.textContent='No players online';}
map.on('mousemove',e=>{const x=Math.floor(e.latlng.lng),z=Math.floor(-e.latlng.lat);hover={x,z,dim};document.getElementById('coords').textContent=`X: ${x} Z: ${z}`;});
map.on('mouseout',()=>{hover=null;lastHover='';document.getElementById('biome').textContent='Biome: —';});
setInterval(async()=>{if(!hover||biomeBusy)return;const h={...hover},key=`${h.dim}/${h.x}/${h.z}`;if(key===lastHover)return;biomeBusy=true;try{const b=await json(`/biome/${key}.json`);if(hover&&dim===h.dim&&hover.x===h.x&&hover.z===h.z){document.getElementById('biome').textContent='Biome: '+(b.biome||'not mapped');lastHover=b.biome?key:'';}}catch(e){}finally{biomeBusy=false;}},350);
async function update(){if(busy)return;busy=true;try{latest=await json('/status.json');if(latest.ui_version!=='0030.1')throw Error('Server/UI version mismatch');document.getElementById('world').textContent=latest.world||'Waiting for world';for(const d of latest.dimensions){document.getElementById(d.id+'-count').textContent=d.count;const prev=dimensionCounts.get(d.id);if(latest.cache_ready&&prev>0&&d.count===0){forgetDimension(d.id);if(d.id===dim){for(const item of terrain.cells.values()){item.canvas.getContext('2d').clearRect(0,0,256,256);item.pending=null;item.version=null;}}}if(latest.cache_ready)dimensionCounts.set(d.id,d.count);}if(initial&&latest.cache_ready&&center())initial=false;updatePlayers(latest.players||[]);const a=latest.active;status.textContent=latest.status+(a?` — ${a.dimension} (${a.x}, ${a.z}): ${a.columns}/256 columns`:'')+` · queue ${latest.queue} · players ${latest.matching_players}/${latest.online_players}`;const pending=await terrain.refresh(dim);if(pending)status.textContent+=` · ${pending} zoom tiles pending`;const j=latest.offline||latest.last_offline;if(j)status.textContent+=` · Fullrender: ${j.regions_done}/${j.regions_total} accessible regions, ${j.rendered} chunks, ${j.errors} errors${j.result?' · '+j.result:''}`;status.textContent+=` · ${Number(latest.render_rate||0).toFixed(1)} chunks/s · ${latest.offline_budget} chunks / ${latest.offline_ms} ms · ${latest.texture_count} textures · ${Object.values(latest.offline_sources||{}).reduce((a,b)=>a+b,0)} source regions`;if(j?.retries)status.textContent+=` · ${j.retries} region retries`;if(!latest.snapshot_ready)status.textContent+=' · Saved world API unavailable';}catch(e){status.textContent=`HTTP status unavailable: ${e}`;}finally{busy=false;}}
map.on('moveend zoomend',update);light.onchange=update;update();setInterval(update,2000);
