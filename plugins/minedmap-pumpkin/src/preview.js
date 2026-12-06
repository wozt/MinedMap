'use strict';
const map=L.map('map',{crs:L.CRS.Simple,minZoom:-3,maxZoom:8,attributionControl:false});
const bounds=[[0,0],[16,16]];map.fitBounds(bounds);
let overlay=null, light=null, ready=false;
const status=document.getElementById('status'),button=document.getElementById('light');
button.onclick=()=>{if(light){if(map.hasLayer(light))map.removeLayer(light);else light.addTo(map);}};
async function update(){
 try{
  const res=await fetch('/status.json',{cache:'no-store'});if(!res.ok)throw Error(res.status);
  const s=await res.json();status.textContent=`Chunk (${s.chunk_x}, ${s.chunk_z}) — ${s.status}: ${s.sampled}/${s.total} blocks${s.unknown?' — unknown block/biome detected':''}`;
  if(s.status==='ready'&&!ready){overlay=L.imageOverlay('/map.png',bounds).addTo(map);light=L.imageOverlay('/light.png',bounds,{opacity:0.75});button.disabled=false;ready=true;}
 }catch(e){status.textContent=`HTTP status unavailable: ${e}`;}
 setTimeout(update,2000);
}
update();
