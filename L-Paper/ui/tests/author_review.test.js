"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const review = require("../author-review.js");
const cmds = require("../commands.js");
const sample = require("../../docs/record-example.json");

test("same registry filters unavailable document operations", () => {
  const ids = mode => cmds.items(mode).map(x=>x.id);
  assert.ok(ids("word").includes("pdf") && ids("paper").includes("pdf"));
  assert.ok(!ids("text").includes("pdf"));
  assert.ok(!ids("word").includes("preflight"));
  assert.ok(ids("paper").includes("evidence"));
  assert.deepEqual(ids("unknown"),[]);
});
test("chapter moves, exclusions and found terms update prerequisites", () => {
  const a={id:"a",include:true,terms:[{term:"data"}]};
  const b={id:"b",include:true,terms:[{term:"plot"}]};
  const pairs=[["plot","DATA"]];
  assert.equal(review.continuity([a,b],pairs).size,0);
  assert.match([...review.continuity([b,a],pairs).get("b")][0],/第 2 章/);
  a.include=false;
  assert.match([...review.continuity([a,b],pairs).get("b")][0],/取消/);
  b.found=[{term:"DATA",on:true}];
  assert.equal(review.continuity([a,b],pairs).size,0);
});
test("follow evidence through a table and omit withdrawn figures", () => {
  const s={...sample,tables:[{...sample.tables[0],id:"R1"}],figures:{items:[
    {title:"via table", evidence:["R1"]}, {status:"removed",evidence:["E1"]}, {evidence:["E2"]}]}};
  assert.deepEqual(review.evidence(s,s.experiments[0]).figures.map(f=>f.title),["via table"]);
  assert.equal(review.evidence(s,s.experiments[1]).unknown,true);
});
test("decision validates intent, carries the snapshot and requires author input", () => {
  const e=sample.experiments[0];
  assert.equal(review.decision("measure",e," "),null);
  assert.equal(review.decision("other",e,"abc"),null);
  assert.deepEqual(review.decision("note",e," limited "),{action:"note",evidence:e,text:"limited"});
});
test("only a selected notation ID can introduce a reference in the flow DSL", () => {
  const dsl=review.graph({...sample.experiments[0],title:'"\nvar x = "@demo" $demo$'},"time_1",false);
  assert.equal(dsl.split("\n").filter(line=>line.startsWith("var ")).length,0);
  assert.deepEqual(dsl.match(/@\w+/g),["@time_1"]);
  assert.match(dsl,/14\.20/);
  assert.doesNotMatch(review.graph(sample.experiments[1],"",true),/result:|\?/);
  assert.throws(()=>review.graph(sample.experiments[0],"x\nend",false));
});
test("only theme and line presentation can cross from a prior flow",()=>{
  const src={dsl:"fig old",theme:"mono",lines:{data:{color:"888888",dash:"dash",width:2,meaning:"old"}},discussion:{source:"old"},vars_new:[{}]};
  assert.deepEqual(review.appearance(src),{theme:"mono",lines:{data:{color:"888888",dash:"dash",width:2}}});
  assert.throws(()=>review.appearance({timeline:{}}));
});
