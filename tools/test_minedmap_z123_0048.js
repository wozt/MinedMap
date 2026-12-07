const assert=require('node:assert/strict');
function childCoords(level,x,z){const factor=1<<(level-1);const out=[];for(let dz=0;dz<factor;dz++)for(let dx=0;dx<factor;dx++)out.push([x*factor+dx,z*factor+dz]);return out;}
assert.deepEqual(childCoords(2,3,-1),[[6,-2],[7,-2],[6,-1],[7,-1]]);
assert.equal(childCoords(3,0,0).length,16);
assert.equal(new Set(childCoords(3,-2,5).map(v=>v.join(','))).size,16);
console.log('0048 z123 browser coordinate regression passed');
