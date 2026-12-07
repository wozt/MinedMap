// Exercise actual JS geometry and inspect dispatch wiring.
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path');
const s=fs.readFileSync(path.join(__dirname,'../plugins/minedmap-pumpkin/src/preview.js'),'utf8');
const f=s.match(/function fallbackRect\(level,c,childLevel,x,z\)\{[^\n]+\}/)[0];
const rect=new Function('const TILE=512;'+f+';return fallbackRect;')();
assert.deepEqual(rect(7,{x:-1,y:-1},6,-2,-2),[0,0,256,256]);
assert.deepEqual(rect(7,{x:-1,y:-1},6,-1,-1),[256,256,256,256]);
assert.deepEqual(rect(9,{x:2,y:-3},5,47,-33),[480,480,32,32]);
assert.ok(s.includes('updateWhenIdle:false'));assert.ok(s.includes("map.on('move',"));
assert.ok(s.includes('/zoom-fallback/'));assert.ok(s.includes('layer.isVisible(c)'));
assert.ok(s.includes('parsed.level===2'));assert.ok(!s.includes('Z1_TTL'));
console.log('0053 fallback geometry, drag dispatch and Z2 dispatch passed');
