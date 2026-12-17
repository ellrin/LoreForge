"use strict";
const assert = require("node:assert/strict");
global.window = {};
global.document = { createElement: () => ({ style: {} }), fonts: { ready: Promise.resolve() }, head: { append() {} }, querySelector: () => null };
require("../../mathsvg.js");
require("../plot.js");
require("../charts.js");
const LP = window.LorePlot;
function bars(n, step, max, horizontal, mode, gap = 0.04) {
  const series = Array.from({length:n}, (_,i)=>({y:"s"+i}));
  const tbl = {columns:["cat",...series.map(s=>s.y)],rows:[["A",...series.map(()=>0.3)]]};
  const st = LP.resolveStyle("", [], {"bars.max_mm": max, "bars.gap":gap});
  const plan = LP.CHARTS.bar.prepare({type:"bar",x:"cat",series,opts:{horizontal,mode}},tbl,st);
  const band = Object.assign(()=>200,{step});
  const val = Object.assign(y=>y,{range:[0,100]});
  const c = {sx:horizontal?val:band, sy:horizontal?band:val, out:[], shapes:{rects:[]},inset:true};
  plan.draw(c);
  const rects = c.shapes.rects, key = horizontal?"h":"w", pos=horizontal?"y":"x";
  assert.equal(rects.length,n);
  for(const [i,r] of rects.entries()){
    assert.ok(r[key] > 0 && r[key] <= (max > 0 ? max*LP._.PT : Math.abs(step)));
    assert.ok(Math.abs(r[pos]+r[key]/2-plan.barAt(c,0,i)) < 1e-6);
    if(i && mode==="group")assert.ok(r[pos]>=rects[i-1][pos]+r[key]-1e-6);
  }
  assert.ok(Math.abs(rects[0][pos]+rects.at(-1)[pos]+rects.at(-1)[key]-400)<1e-6);
  return rects[0][key];
}
for(const horizontal of [true,false]){
  const step = horizontal ? -200 : 200;
  for(const mode of ["group","stacked","percent"]){
    assert.equal(bars(1,step,6,horizontal,mode),6*LP._.PT);
    bars(3,step,6,horizontal,mode);
  }
  bars(25,step,6,horizontal,"group",1);
  assert.equal(bars(1,10,6,horizontal,"group"),8);
  assert.equal(bars(1,step,0,horizontal,"group"),160);
}
const series = [{y:"value", err_low:"lo", err_high:"hi"}];
const table = {columns:["cat","value","lo","hi"], rows:[["A",6,2,9],["B",8,null,null]]};
const make = horizontal => LP.CHARTS.bar.prepare({type:"bar",x:"cat",series,opts:{sort:"desc",horizontal}},table,LP._.ROOT_STYLE);
for (const horizontal of [true,false]){
  const p=make(horizontal);
  assert.deepEqual((horizontal?p.x:p.y).values,[8,8,2,9]);
  assert.equal(p.barTop(1,0),9);
  const band=Object.assign(k=>10+k*30,{step:30});
  const val=Object.assign(y=>y,{range:[0,10]});
  const c={sx:horizontal?val:band,sy:horizontal?band:val,out:[],inset:true};
  p.draw(c);
  assert.ok(c.out.join("").includes(horizontal?"M2 40L9 40":"M40 2L40 9"));
}
table.rows[0][2]=null;
assert.throws(()=>make(false), /區間/);

// Without a private style even the largest print column has a finite cap.
// An overly wide or disabled per-chart override cannot defeat the style.
const root = LP.resolveStyle("clean", []);
assert.equal(LP.paperBarLimit(root, 170, 100), 24 / LP._.PT);
assert.equal(LP.paperBarLimit(root, 85, 30), 5);
for (const width of [0, 50, undefined]) {
  const st = LP.resolveStyle("clean", [], {"bars.max_mm": width});
  assert.equal(LP.paperBarLimit(st, 160, 90, 6), 6);
}
assert.equal(LP.paperBarLimit(LP.resolveStyle("", [], {"bars.max_mm": 4}), 170, 100, 6), 4);
assert.equal(root.bars.max_mm, undefined);
