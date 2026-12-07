// Node-only check of the actual half-step selection logic.
const assert=require('node:assert/strict');
const fs=require('node:fs');
const path=require('node:path');
const s=fs.readFileSync(path.join(__dirname,'../plugins/minedmap-pumpkin/src/preview.js'),'utf8');
const fn=s.match(/function nativeZoom\(z,previous\)\{[^\n]+\}/)[0];
const native=new Function('z','previous','const NATIVE_MIN=-5,NATIVE_MAX=3;'+fn+';return nativeZoom(z,previous)');
for(let n=-5;n<=3;n++){
  assert.equal(native(n,n),n);
  if(n<3){assert.equal(native(n+.5,n),n);assert.equal(native(n+1,n),n+1);}
  if(n>-5){assert.equal(native(n-.5,n),n);assert.equal(native(n-1,n),n-1);}
}
assert.equal(native(3.5,3),3);assert.equal(native(4,3),3);assert.equal(native(3.5,3),3);assert.equal(native(3,3),3);
assert.ok(s.includes('delete e.viewprereset'),'Leaflet must retain the grid at a virtual zoom');
assert.ok(s.includes('tileSize:TILE')&&s.includes('const NATIVE_MIN=-5,NATIVE_MAX=3,DISPLAY_MAX=4,TILE=512'));
console.log('0035 virtual zoom: 9 physical levels, 19 display positions; all transitions passed');
