const assert=require('node:assert/strict'),fs=require('node:fs'),vm=require('node:vm');
const src=fs.readFileSync('plugins/minedmap-pumpkin/src/preview.js','utf8');
const a=src.indexOf('function parseSharedView('),b=src.indexOf('function centerSharedView(',a);
assert.ok(a>=0&&b>a);
const {parseSharedView,parseCoordinate,sharedHash}=vm.runInNewContext(src.slice(a,b)+'\n({parseSharedView,parseCoordinate,sharedHash})',{URLSearchParams});
const plain=v=>JSON.parse(JSON.stringify(v));
for(const dimension of ['overworld','the_nether','the_end'])for(let zoom=0;zoom<=9;zoom+=.5){
 const v={dimension,x:-12345,z:6789,zoom};assert.deepEqual(plain(parseSharedView(sharedHash(dimension,v.x,v.z,zoom))),v);
}
for(const h of ['', '#dim=overworld&x=&z=0&zoom=4','#dim=bad&x=0&z=0&zoom=4','#dim=overworld&x=0&x=1&z=0&zoom=4','#dim=overworld&x=30000001&z=0&zoom=4','#dim=overworld&x=0&z=0&zoom=9.5','#dim=overworld&x=0&z=0&zoom=4.2'])assert.equal(parseSharedView(h),null,h);
for(const x of ['', 'NaN','Infinity','1e3','1.5','30000001'])assert.equal(parseCoordinate(x),null);
assert.equal(parseCoordinate('-30000000'),-30000000);assert.equal(parseCoordinate(' 0 '),0);
const end=src.indexOf('let pendingSharedView=',b);const calls=[];
const center=vm.runInNewContext(src.slice(b,end)+'\ncenterSharedView',{enabledDimensions:[true,false,true],dimensionIds:['overworld','the_nether','the_end'],initial:true,select:d=>calls.push(d),map:{setView:(p,z)=>calls.push([Array.from(p),z])}});
assert.equal(center({dimension:'the_nether',x:1,z:2,zoom:4}),false);assert.equal(calls.length,0);
assert.equal(center({dimension:'the_end',x:-1,z:2,zoom:0.5}),true);assert.deepEqual(calls,['the_end',[[-2,-1],3.5]]);
assert.ok(src.includes('if(initial&&center())initial=false;applySharedView();'));
console.log('0069: share links, coordinate validation, disabled dimensions and zoom conversion passed');
