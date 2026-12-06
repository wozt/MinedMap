'use strict';
const map=L.map('map',{crs:L.CRS.Simple,minZoom:0,maxZoom:7,zoomSnap:1,attributionControl:false}).setView([0,0],2);
const views=new Map(),layers=new Map();let dim='overworld',generation=0,latest=null,initial=true,busy=false;
const status=document.getElementById('status'),light=document.getElementById('light');
function clear(){for(const item of layers.values()){map.removeLayer(item.base);if(item.light)map.removeLayer(item.light);}layers.clear();}
function center(){const d=latest?.dimensions?.find(d=>d.id===dim);if(d?.center){map.setView([-d.center[1]*16-8,d.center[0]*16+8],2);return true;}return false;}
function select(next){if(dim===next)return;views.set(dim,[map.getCenter(),map.getZoom()]);dim=next;generation++;clear();document.querySelectorAll('[data-dim]').forEach(b=>b.classList.toggle('active',b.dataset.dim===dim));const old=views.get(dim);if(old)map.setView(...old);else if(!center())map.setView([0,0],2);initial=!old&&!latest?.dimensions?.find(d=>d.id===dim)?.center;}
document.querySelectorAll('[data-dim]').forEach(b=>b.onclick=()=>select(b.dataset.dim));document.getElementById('center').onclick=()=>center();
light.onchange=()=>{generation++;clear();};
let hover=null, lastHover='', biomeBusy=false;
map.on('mousemove',e=>{const x=Math.floor(e.latlng.lng),z=Math.floor(-e.latlng.lat);hover={x,z,dim};document.getElementById('coords').textContent=`X: ${x} Z: ${z}`;});
map.on('mouseout',()=>{hover=null;lastHover='';document.getElementById('biome').textContent='Biome: —';});
setInterval(async()=>{document.getElementById('footer-dim').textContent=dim;if(!hover||biomeBusy)return;const h={...hover,dim},key=`${dim}/${h.x}/${h.z}`;if(key===lastHover)return;biomeBusy=true;try{const b=await json(`/biome/${key}.json`);if(hover&&dim===h.dim&&hover.x===h.x&&hover.z===h.z){document.getElementById('biome').textContent='Biome: '+(b.biome||'not mapped');lastHover=b.biome?key:'';}}catch(e){document.getElementById('biome').textContent='Biome: unavailable';}finally{biomeBusy=false;}},350);
async function json(path){const r=await fetch(path,{cache:'no-store'});if(!r.ok)throw Error(r.status);return r.json();}
function overlay(x,z,revision,layer){const b=[[-(z+1)*512,x*512],[-z*512,(x+1)*512]];return L.imageOverlay(`/region/${dim}/${x}/${z}/${layer}.png?r=${revision}`,b,{opacity:layer==='light'?0.75:1,interactive:false});}
async function update(){if(busy)return;busy=true;try{
 latest=await json('/status.json');if(latest.ui_version!=='0013')throw Error('Server/UI version mismatch');document.getElementById('world').textContent=latest.world||'Waiting for world';for(const d of latest.dimensions){document.getElementById(d.id+'-count').textContent=d.count;}
 if(initial&&center())initial=false;
 const a=latest.active;status.textContent=latest.status+(a?` — ${a.dimension} (${a.x}, ${a.z}): ${a.columns}/256 columns`:'')+` · queue ${latest.queue} · players ${latest.matching_players}/${latest.online_players} · probes ${latest.chunk_probes} · misses ${latest.chunk_misses}`;
 const token=generation,current=dim,b=map.getBounds();let x0=Math.floor(b.getWest()/512),x1=Math.floor(b.getEast()/512),z0=Math.floor(-b.getNorth()/512),z1=Math.floor(-b.getSouth()/512);
 // Bound viewport requests; show a useful message when a very wide view needs zooming.
 if(x1-x0>32||z1-z0>32){status.textContent+=' · Zoom in to load tiles';return;}
 const data=await json(`/regions/${current}/${x0}/${z0}/${x1}/${z1}.json`);if(token!==generation||current!==dim)return;
 const wanted=new Set();let created=0;for(const [x,z,r] of data.tiles){const k=`${x},${z}`;wanted.add(k);const old=layers.get(k);if(old&&old.revision===r)continue;if(created>=32)continue;created++;if(old){map.removeLayer(old.base);if(old.light)map.removeLayer(old.light);}const base=overlay(x,z,r,'map'),l=light.checked?overlay(x,z,r,'light'):null;const item={base,light:l,revision:r};layers.set(k,item);const failed=()=>{if(layers.get(k)===item){map.removeLayer(base);if(l)map.removeLayer(l);layers.delete(k);}};base.on('error',failed);if(l)l.on('error',failed);base.addTo(map);if(l)l.addTo(map);}
 for(const [k,item] of layers){if(!wanted.has(k)){map.removeLayer(item.base);if(item.light)map.removeLayer(item.light);layers.delete(k);}}
 if(data.pending)status.textContent+=` · ${data.pending} region previews pending`;if(data.limited)status.textContent+=' · Zoom in to display more regions';if(latest.offline){const j=latest.offline;status.textContent+=` · Fullrender: ${j.regions_done}/${j.regions_total} regions, ${j.rendered} chunks, ${j.errors} errors`;}if(latest.paused)status.textContent+=' · paused';status.textContent+=` · ${latest.texture_count} textures`;if(!latest.snapshot_ready)status.textContent+=' · Offline snapshot not staged';
 }catch(e){status.textContent=`HTTP status unavailable: ${e}`;}finally{busy=false;}}
update();setInterval(update,2000);
