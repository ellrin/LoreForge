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
      window.LoreShell = {toast:(message,options)=>window.notice={message,options}};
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
          return reply({job:"sample"});
        }
        throw Error("unexpected API");
      };
      LoreMakeDeck.mount({before:"#anchor", key:"lr.todeck",source:async()=>paper});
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
    await p.getByRole("button",{name:"先看大綱"}).click();
    await p.waitForFunction(()=>opened.length===1);
    assert.deepEqual(await ev(()=>requests),[{source:{kind:"lr",sha:"doc-a"},length:"standard",
      lang:"zh",notes:"zh",style:"other",mode:"review",presenter:"person-2",supervisor:""}]);
    assert.deepEqual(await ev(()=>opened),[["sc",{job:"sample"}]]);
    assert.deepEqual(errors,[]);
    console.log("PASS concurrent open, stale results, focus, choices, outline and job handoff");
  } finally { await browser.close(); }
}
run().catch(error=>{console.error(error);process.exitCode=1;});
