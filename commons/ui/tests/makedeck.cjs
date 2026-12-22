// node commons/ui/tests/makedeck.cjs with playwright-core and Chrome. No model or live service.
"use strict";
const { chromium } = require("playwright-core");
const assert = require("node:assert/strict");
const path = require("node:path");

async function run() {
  const browser = await chromium.launch({channel:"chrome",headless:true});
  try {
    const p = await browser.newPage();
    const errors = [];
    p.on("pageerror", e=>errors.push(e.message));
    p.setDefaultTimeout(4000);
    await p.route("**/*", route=>{
      if (route.request().url() !== "http://fixture.test/") {
        errors.push("unexpected network request");
        return route.abort();
      }
      return route.fulfill({contentType:"text/html",body:'<button id="anchor">AI</button>'});
    });
    await p.goto("http://fixture.test/");
    await p.addScriptTag({path:path.join(__dirname,"../makedeck.js")});
    const ev = fn=>p.evaluate(fn);
    await ev(()=>{
      window.icon = ()=>document.createElement("i");
      window.opened = [];
      window.LoreLinks = {ports:{sc:1}, refresh:async()=>{}, open:(...args)=>opened.push(args)};
      window.LoreShell = {toast:(message,options)=>window.notice={message,options,close(){this.closed=true;}}};
      window.paper = {kind:"lr",sha:"doc-a"};
      window.peopleCalls = 0;
      window.requests = [];
      window.reply = value=>({ok:true,json:async()=>value});
      window.fetch = async(url,options)=>{
        if(url.endsWith("/api/info")) return reply({styles:peopleCalls ? ["new","other"] : ["old"]});
        if(url.endsWith("/people")) {
          const n = ++window.peopleCalls;
          if(n===1) await new Promise(resolve=>window.finishOld=resolve);
          return reply({people:[{id:"person-"+n,name:"Speaker "+n}],presenter:"person-"+n});
        }
        if(url.endsWith("/api/todeck")){
          requests.push(JSON.parse(options.body));
          if (window.fail) return {ok:false,json:async()=>({error:"offline",alternative:{label:"retry",engine:"local"}})};
          return reply({job:"sample"});
        }
        throw Error("unexpected API");
      };
      LoreMakeDeck.mount({before:"#anchor", key:"lr.todeck",documentId:()=>paper?.sha??paper?.path,source:async()=>paper});
      return Promise.all([LoreMakeDeck.open(),LoreMakeDeck.open()]);
    });
    await p.waitForFunction(()=>!!window.finishOld);
    assert.equal(await p.locator(".tdk-card").count(),1);
    await p.keyboard.press("Escape");
    await p.click("#actDeck");
    await p.click('.tdk-bases button[title="other"]');
    await ev(()=>finishOld());
    await p.waitForFunction(()=>document.activeElement.title==="other");
    assert.equal(await ev(()=>JSON.parse(localStorage["lr.todeck"]).style),"other");
    for(const [width,height] of [[720,370],[1024,520],[320,410],[1280,780]]) {
      await p.setViewportSize({width,height});
      await p.waitForFunction(()=>document.querySelector(".tdk-card").getBoundingClientRect().bottom<=innerHeight-7);
      const deck = p.getByRole("button",{name:"先看大綱"});
      await deck.scrollIntoViewIfNeeded();
      const {x,y,width:w,height:h}=await deck.boundingBox();
      assert.ok(x>=0 && y>=0 && x+w<=width && y+h<=height);
      assert.ok(await p.locator(".tdk-card").evaluate(el=>el.scrollWidth<=el.clientWidth+1));
    }
    await p.getByRole("button",{name:"先看大綱"}).click();
    await p.waitForFunction(()=>opened.length===1);
    assert.deepEqual(await ev(()=>requests),[{source:{kind:"lr",sha:"doc-a"},length:"standard",
      lang:"zh",notes:"zh",style:"other",mode:"review",presenter:"person-2",supervisor:""}]);
    assert.deepEqual(await ev(()=>opened),[["sc",{job:"sample"}]]);
    for (const [first,second] of [
      [{kind:"lr",sha:"doc-a"}, {kind:"lr",sha:"doc-b"}],
      [{kind:"pc",path:"paper-a"}, {kind:"pc",path:"paper-b"}],
    ]) {
      await p.evaluate(src=>{window.requests=[];window.paper=src;window.fail=true;}, first);
      await p.click("#actDeck");
      if(first.kind==="lr") assert.equal(await ev(()=>notice.closed),true);
      await p.locator(".tdk-who select").first().selectOption("");
      await ev(()=>Promise.all([LoreMakeDeck.create(undefined,"direct"),LoreMakeDeck.create(undefined,"direct")]));
      const original = await ev(()=>requests[0]);
      assert.equal(original.presenter,"");
      assert.equal(original.mode,"direct");
      assert.deepEqual(original.source,first);
      assert.equal(await ev(()=>requests.length),1);
      // A fresh people response would select a new presenter. A retry keeps the original choice.
      await p.waitForSelector(".tdk-who select");
      await ev(async()=>{
        window.fail=false;
        const retry=notice.options.action.run;
        await retry();
        await retry();
      });
      assert.deepEqual(await ev(()=>requests),[original,{...original,engine:"local"}]);
      await ev(()=>{window.fail=true;return LoreMakeDeck.create();});
      await p.evaluate(src=>{window.paper=src;return notice.options.action.run();},second);
      assert.equal(await ev(()=>requests.length),3);
      assert.match(await ev(()=>notice.message),/已切換論文/);
    }
    for (const [first,second] of [
      [{kind:"lr",sha:"doc-a"}, {kind:"lr",sha:"doc-b"}],
      [{kind:"pc",path:"paper-a"}, {kind:"pc",path:"paper-b"}],
    ]) {
      await p.evaluate(src=>{window.paper=src;window.fail=false;}, first);
      const count = await ev(()=>requests.length);
      await p.click("#actDeck");
      await p.waitForSelector(".tdk-who select");
      await p.evaluate(src=>{window.paper=src;}, second);
      await p.getByRole("button",{name:"先看大綱"}).click();
      assert.equal(await ev(()=>requests.length),count);
      assert.equal(await p.locator(".tdk-card").count(),0);
      assert.match(await ev(()=>notice.message),/已切換論文/);
    }
    await ev(async()=>{
      window.fail=false;
      let ready=false;
      const send=window.fetch;
      window.fetch=async(url,options)=>!ready && url.endsWith("/api/info") ? {ok:false} : send(url,options);
      LoreLinks.open=(...args)=>{ready=true;opened.push(args);};
      window.opened=[];
      const job=LoreMakeDeck.create();
      window.paper={kind:"pc",path:"paper-c"};
      await job;
    });
    assert.deepEqual(await ev(()=>opened),[["sc",{},{background:true}],["sc",{job:"sample"}]]);
    assert.deepEqual(await ev(()=>requests.at(-1).source),{kind:"pc",path:"paper-b"});
    console.log("PASS Reader and Paper, single submission, direct, retry, source changes and background start");
    assert.deepEqual(errors,[]);
    console.log("PASS concurrent open, stale results, focus, choices, outline and job handoff");
  } finally { await browser.close(); }
}
run().catch(error=>{console.error(error);process.exitCode=1;});
