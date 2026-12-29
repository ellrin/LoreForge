// From the repo root, with playwright-core and a local Chrome installation:
// node L-Chron/tests/home.cjs. All requests are intercepted, including external fonts.
const { chromium } = require("playwright-core");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

async function run() {
  const browser = await chromium.launch({headless:true, channel:"chrome"});
  try {
    const p = await browser.newPage({viewport:{width:1400,height:900},reducedMotion:"no-preference"});
    const ev = f => p.evaluate(f), click = s => p.click(s);
    const errors = [];
    p.on("pageerror",e=>{console.error(e);errors.push(e.message)});
    p.setDefaultTimeout(4500);
    const shots = process.env.CHRON_SHOTS;
    const shot = async label => {
      if (shots) await p.screenshot({path:path.join(shots,"lf-chron-"+label+".jpg"),quality:92});
    };
    const base = "http://chron.test/";
    let count = 8;
    const web = process.env.CHRON_WEB || "L-Chron/web";
    await p.route("**/*", route=>{
      const u=new URL(route.request().url()), n=u.pathname.substring(1)||"index.html";
      if (u.host!=="chron.test") errors.push("unexpected external request");
      if (u.host!=="chron.test" || !/^[\w./-]+$/.test(n) || n.includes("..")) return route.abort();
      if (n==="api/starters") return route.fulfill({json:[]});
      if (n==="api/projects") {
        if (count===-1) return route.fulfill({status:503,json:{error:"測試中斷"}});
        const names=["具身智慧與機器人研究","研究工具改版","研究分享會","春季行程","書稿修訂","閱讀練習","著色器練習","統計推論"];
        const cards=Array.from({length:count},(_,i)=>{
          const activity={};
          for (let j=0;j<84;j++) if ((i*2+j*3)%7 < [6,5,3,2,2,4,1,3][i%8]) {
            activity[new Date(Date.UTC(2026,11,16-j)).toISOString().slice(0,10)] = (j*19+i)%5+1;
          }
          return {
            project:{id:"p_"+i,name:i===8?"<img src=x>":names[i%8]+(i<8?"":" "+i),tags:i%8>=5?["kind:learning"]:[]},
            top:[], overview:{pct:i===9 || count===1?null:[72,54,85,64,38,66,43,80][i%8],incomplete:i===9,
              due:count===1 ? null : ["2027-01-24","2026-12-28","2026-12-18","2027-03-16","2027-02-12"][i%8]||null,
              through:"2026-12-16",activity}
          };
        });
        return route.fulfill({json:cards});
      }
      const shared=["theme.css","theme.js","base.css","shell.js","icons.js","choices.js","focus.js"];
      const file=(shared.includes(n)?"commons/ui/":web+"/")+n;
      return fs.existsSync(file)&&fs.statSync(file).isFile()?route.fulfill({path:file}):route.fulfill({json:{}});
    });
    await p.goto(base);
    await p.waitForSelector(".ov-city");
    assert.equal(await p.locator(".rail").count(), 0);
    assert.equal(await p.locator("#actAI").count(), 1);
    assert.equal(await p.locator(".ov-bottom, .ov-echo, #qin").count(), 0);
    assert(await p.isVisible("[data-create]"));
    await click("[data-create]");
    await p.waitForSelector('.menu [role="menuitem"]');
    await p.locator('.menu button', { hasText: "新增專案" }).click();
    await p.waitForSelector("dialog.create[open]");
    await click("dialog.create #cancel");
    assert.equal(await p.locator("dialog.create[open]").count(), 0);
    await click("[data-create]");
    await p.locator('.menu button', { hasText: "手動記一筆" }).click();
    await p.waitForSelector("dialog.lore-form[open]");
    await click("dialog.lore-form .close");
    assert.equal(await p.locator("dialog.lore-form[open]").count(), 0);
    await click("[data-create]");
    await p.locator('.menu button', { hasText: "手動新增里程碑" }).click();
    await p.waitForSelector("dialog.lore-form[open]");
    await click("dialog.lore-form .close");
    assert.equal(await p.locator("dialog.lore-form[open]").count(), 0);
    // A standalone server without a LoreForge home serves the base CSS and no theme script.
    const backdrop = () => ev(()=>getComputedStyle(document.querySelector(".chron")).backgroundImage);
    await ev(()=>{
      delete document.documentElement.dataset.theme;
      delete document.documentElement.dataset.mode;
    });
    assert.equal(await backdrop(),"none");
    await ev(()=>LoreTheme.show("shibuya"));
    await p.mouse.move(10,10);
    await p.waitForFunction(()=>ChronOverview.view.angle>.65);
    assert.equal(await p.locator(".ov-meter").count(),8);
    await shot("home");
    // Target a label while the CSS box has changed but before the observer
    // delivers the canvas resize. The browser stretches the last painted frame.
    assert.equal(await ev(()=>{
      const canvas = document.createElement("canvas");
      canvas.style.cssText="width:492px;height:344px;position:absolute;top:0;left:0";
      document.body.append(canvas);
      const c=canvas.getContext("2d"), text=c.fillText.bind(c);
      let label, opened;
      c.fillText=(s,x,y)=>{
        const m=c.getTransform();
        label=[x*m.a+m.e,(y-5)*m.d+m.f];
        text(s,x,y);
      };
      const session=ChronCity.mount(canvas,[{id:"one",code:"P1",pct:55,tone:"ice"}],
        {paused:true,angle:0},id=>{opened=id;});
      canvas.style.height="800px";
      const box=canvas.getBoundingClientRect();
      canvas.dispatchEvent(new MouseEvent("click",{
        clientX:box.left+label[0]*box.width/canvas.width,
        clientY:box.top+label[1]*box.height/canvas.height,
      }));
      session.destroy();canvas.remove();return opened;
    }),"one");
    const selectedName = () => p.locator(".ov-focus h2").textContent();
    const homeName = await selectedName();
    const other = p.locator(".ov-link").nth(2);
    const otherName = await other.locator("b").textContent();
    assert.notEqual(otherName, homeName);
    await other.focus();
    assert.equal(await selectedName(),otherName);
    await p.locator(".ov-sort").focus();
    assert.equal(await selectedName(),homeName);
    await other.hover();
    assert.equal(await selectedName(),otherName);
    await shot("linked");
    await p.mouse.move(10,10);
    assert.equal(await selectedName(),homeName);
    const tower = await ev(()=>{
      const c=document.querySelector(".ov-city"), b=c.getBoundingClientRect();
      c.dispatchEvent(new PointerEvent("pointerenter"));
      for (let y=.16;y<.9;y+=.04) for (let x=.14;x<.91;x+=.04) {
        c.dispatchEvent(new PointerEvent("pointermove",{clientX:b.left+x*b.width,clientY:b.top+y*b.height}));
        if (c.title) return c.title;
      }
    });
    assert.ok(tower);
    assert.equal(await selectedName(),tower);
    assert.equal(await p.locator(".ov-item.selected b").first().textContent(),tower);
    await ev(()=>document.querySelector(".ov-city").dispatchEvent(new PointerEvent("pointerleave")));
    assert.equal(await selectedName(),homeName);
    await p.locator(".ov-city").hover();
    const angle = await ev(()=>ChronOverview.view.angle);
    await p.waitForTimeout(150);
    assert.equal(await ev(()=>ChronOverview.view.angle),angle);
    await click("[data-motion]");
    await p.waitForTimeout(120);
    const frozen=await ev(()=>ChronOverview.view.angle);
    await p.waitForTimeout(160);
    assert.equal(await ev(()=>ChronOverview.view.angle),frozen);
    await click("[data-motion]");
    await p.waitForFunction(a=>ChronOverview.view.angle>a, frozen);
    await p.emulateMedia({reducedMotion:"reduce"});
    await p.waitForTimeout(150);
    const paused = await ev(()=>ChronOverview.view.angle);
    await p.waitForTimeout(160);
    assert.equal(await ev(()=>ChronOverview.view.angle),paused);
    const themes = await ev(()=>LoreTheme.THEMES.map(t=>t.id));
    assert.equal(themes.length,20);
    for (const id of themes) {
      await p.evaluate(id=>LoreTheme.show(id),id);
      assert.equal(await p.getAttribute("html","data-theme"),id);
      const dark = await p.getAttribute("html","data-mode")==="dark";
      assert.equal((await backdrop()).includes("linear-gradient"),dark,id);
      assert(await ev(()=>document.querySelector(".ov-city").width>0));
    }
    await ev(()=>LoreTheme.show("giftbox"));await shot("light");
    await ev(()=>LoreTheme.show("shibuya"));
    for (const [width,height] of [[1560,960],[1280,800],[1024,768],[920,620],[390,844]]) {
      await p.setViewportSize({width,height});
      await p.waitForTimeout(140);
      const dimensions=await ev(()=>["#main",".ov-left",".ov-right"].map(s=>{
        const x=document.querySelector(s);return [s,x.scrollWidth,x.clientWidth];
      }));
      await shot("w"+width);
      if (width>=920) {
        const bottom = await ev(()=>document.querySelector(".ov-city").getBoundingClientRect().bottom);
        assert(bottom<=height,"city below fold at "+width);
      }
      for(const [s,w,c] of dimensions) assert(w<=c+2,`${width} ${s} ${w} > ${c}`);
    }
    await p.setViewportSize({width:1400,height:900});
    await click(".ov-days");
    // 12 Monday-aligned weeks ending Wed 2026-12-16: 11*7 + 3 = 80 active day buttons + 4 future pads.
    assert.equal(await p.locator(".ov-dates button").count(), 80);
    assert.equal(await p.locator(".ov-dates .ov-pad").count(), 4);
    assert.equal(await p.locator(".ov-weekdays span").count(), 7);
    assert.equal(await p.locator(".ov-months span").count(), 12);
    assert.equal(await p.locator(".ov-weeks > div").count(), 12);
    const dayTexts = await p.locator(".ov-dates button").allTextContents();
    assert(dayTexts.every(t => /^\d{2}$/.test(t)), "day cells must be pure 2-digit numbers");
    const monthTexts = (await p.locator(".ov-months span").allTextContents()).filter(Boolean);
    assert.deepEqual(monthTexts, ["10月", "11月", "12月"]);
    // Bar chart columns align vertically with day grid columns.
    const aligned = await ev(() => {
      const bars = [...document.querySelectorAll(".ov-weeks > div")].map(el => el.getBoundingClientRect().left);
      const cols = Array.from({length: 12}, (_, w) => document.querySelectorAll(".ov-dates > *")[w * 7].getBoundingClientRect().left);
      return bars.every((x, i) => Math.abs(x - cols[i]) < 1.5);
    });
    assert(aligned, "bar chart columns must align vertically with calendar columns");
    await shot("history");
    await click("[data-switch]");
    for(const n of [0,1,3,30,100]){
      count=n;
      await p.reload();
      await p.waitForSelector(n?".ov-city":".empty-main");
      assert.equal(await p.locator(".rail").count(),0);
      assert.equal(await p.locator(".ov-link").count(),Math.min(8,n));
      if(n===0){
        assert(await p.isVisible("#emptyCreate"));
        await click("#emptyCreate");
        await p.waitForSelector("dialog.create[open]");
        await click("dialog.create #cancel");
        assert.equal(await p.locator("dialog.create[open]").count(),0);
      }
      if(n===1||n===3){
        assert.equal(await p.locator(".ov-companion [data-day]").count(),80);
        assert(await p.isVisible(".ov-city"));
        if(n===1){
          assert.match(await p.innerText(".ov-left"),/尚無目標/);
          await ev(()=>LoreTheme.show("shibuya"));
          await shot("single");
        }
      }
    }
    await click('[data-page="1"]');
    assert.equal(await p.locator(".ov-item img").count(),0);
    assert.match(await p.innerText(".ov-rows"),/讀不到/);
    await p.fill(".ov-controls input","練習");
    assert.equal(await p.locator(".ov-rows .ov-study").count(),8);
    await p.selectOption(".ov-controls select","due");
    await click('[data-page="1"]');
    assert.equal(await p.locator("[data-refresh]").count(), 0);
    await ev(() => window.dispatchEvent(new Event("focus")));
    await p.waitForTimeout(130);
    assert.equal(await p.inputValue(".ov-controls input"),"練習");
    assert.equal(await p.inputValue(".ov-controls select"),"due");
    assert.equal(await ev(()=>ChronOverview.view.page),1);
    count=-1;
    await p.reload();await p.waitForSelector(".empty-main");
    assert.equal(await ev(()=>typeof window.CHRON_DEMO),"undefined");
    assert.match(await p.innerText("#main"),/測試中斷/);
    console.log("home, motion, 20 themes, widths, 0/1/3/8/30/100 projects, errors passed");
    await p.goto(base+"?demo");
    await p.waitForSelector(".ov-city");
    assert.equal(await p.locator(".rail").count(),0);
    await click(".ov-link");await p.waitForSelector(".hero");
    assert.equal(await p.locator(".rail").count(),0);
    await click("#projTrigger");await p.waitForSelector("#projMenu:not([hidden])");
    assert.equal(await p.getAttribute("#projTrigger","aria-expanded"),"true");
    assert(await p.locator(".proj-opt[data-pid]").count()>1);
    assert(await p.isVisible("#projMenuAdd"));
    await p.keyboard.press("Escape");await p.waitForSelector("#projMenu[hidden]");
    assert.equal(await p.getAttribute("#projTrigger","aria-expanded"),"false");
    assert.equal(await ev(()=>document.activeElement?.id),"projTrigger");
    await click("#projTrigger");await p.waitForSelector("#projMenu:not([hidden])");
    const nextOpt=p.locator(".proj-opt[data-pid]:not(.on)").first();
    const nextName=await nextOpt.locator(".proj-opt-name").textContent();
    await nextOpt.click();
    await p.waitForFunction(n=>document.querySelector(".proj-title")?.textContent===n,nextName);
    await click("#projTrigger");await p.waitForSelector("#projMenu:not([hidden])");
    await click("#projMenuAdd");await p.waitForSelector("dialog.create[open]");
    await click("dialog.create #cancel");
    assert.equal(await p.locator("dialog.create[open]").count(),0);
    await click(".bc-home");await p.waitForSelector(".ov-city");
    await click(".ov-week button[data-day]");await p.waitForSelector(".chip-x");
    assert.equal(await p.locator("#qin").count(), 0);
    await click("#projAddBtn");
    await p.locator('.menu button', { hasText: "手動記一筆" }).click();
    await p.waitForSelector("dialog.lore-form[open]");
    await click("dialog.lore-form .close");
    await click(".bc-home");await p.waitForSelector(".ov-city");
    await p.goto(base+"?demo&p=p_demo_lang");
    const last=p.locator(".heat i[data-d]").last();
    await last.focus();await p.keyboard.press("Enter");await p.waitForSelector(".chip-x");
    await p.waitForSelector(".tl-cell.open");assert.equal(await p.locator(".tl-cell").count(),1);
    await click(".chip-x");await p.waitForFunction(()=>document.querySelectorAll(".tl-cell").length>5);
    await click("[data-z=week]");await p.waitForSelector('[data-z=week][aria-pressed=true]');
    await click('[data-view="settings"]');
    await p.waitForSelector("#study-project");
    assert(await p.isDisabled("#study-project"));
    await ev(async () => {
      const host=document.createElement("div");document.body.append(host);
      const project={id:"p_test",tags:["other"],anchor:[{name:"新日期"}],layout:"l_changed",intake:{draft:1}};
      window.saved=[];
      const api={isDemo:()=>false,project:async()=>({project}),putProject:async p=>{window.saved.push(p);Object.assign(project,p)}};
      await ChronViews.settings(host,{api,pid:project.id,project:{...project,anchor:[],layout:"l_old"},reloadProjects:()=>{}});
      const box=host.querySelector("#study-project");
      box.checked=true;await box.onchange();box.checked=false;await box.onchange();
    });
    const saved=await ev(()=>window.saved);
    assert.deepEqual(saved[0].tags,["other","kind:learning"]);
    assert.deepEqual(saved[1].tags,["other"]);
    assert.equal(saved[1].layout,"l_changed");
    assert.equal(saved[1].anchor[0].name,"新日期");
    assert.deepEqual(errors,[]);
    console.log("project dashboard, timeline, quick preview, breadcrumb switcher and deep links passed");
  } finally {
    await browser.close();
  }
}
run().catch(e=>{ console.error(e); process.exitCode=1; });
