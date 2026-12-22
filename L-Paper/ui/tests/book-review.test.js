"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const code = require("node:fs").readFileSync(require("node:path").join(__dirname, "../bookjob.js"), "utf8");
const body = code.slice(code.indexOf("const edits ="), code.indexOf("const optSeg ="));
function setup(accept) {
  const calls = [], rows = [{id: "a", title: "One", include: true, found: [{on:false}]}];
  const J = {id:"test"}, opts = {lang:"en"};
  const api = () => ({params: async () => { calls.push("send"); if(accept==="error") throw Error("offline"); }});
  const LoreShell = {ask: async () => {calls.push("ask");return accept;}};
  const ctx = {rows, J, opts, LoreShell, api, makeCards:true, poll:()=>calls.push("poll"), toast:()=>calls.push("error"), paintOpts:()=>{}};
  require("node:vm").runInNewContext(body + "\nthis.apply=setOpt",ctx);
  return {ctx,calls,change:(key="lang",connected=true)=>ctx.apply(key,"zh",{isConnected:connected})};
}

test("replanning checks chapter edits, terms and card preferences and preserves them on cancel",async()=>{
  for(const edit of [c=>c.rows[0].title="Two", c=>c.rows[0].found[0].on=true, c=>c.makeCards=false]) {
    const {ctx,calls,change}=setup(false);
    edit(ctx);
    const before=JSON.stringify(ctx.rows);
    await change();
    assert.deepEqual(calls,["ask"]);
    assert.equal(JSON.stringify(ctx.rows),before);
    assert.equal(ctx.J.busy,false);
    await change("page");
    assert.deepEqual(calls,["ask","send"]);
  }
});

test("only an active confirmed review can replan and failure leaves the previous state intact",async()=>{
  for (const [answer,connected,expected] of [[true,false,["ask"]],[true,true,["ask","send","poll"]],["error",true,["ask","send","error"]]]) {
    const {ctx,calls,change}=setup(answer);
    ctx.rows[0].depth="brief";
    await change("lang",connected);
    assert.deepEqual(calls,expected);
    assert.equal(ctx.opts.lang,expected.includes("poll")?"zh":"en");
    assert.equal(!!ctx.J.keep,expected.includes("poll"));
  }
  const {ctx,calls,change}=setup(false);
  ctx.rows[0].include=false;
  await change();
  assert.deepEqual(calls,["send","poll"]);
  assert.equal(ctx.J.keep.off[0],"a");
});
