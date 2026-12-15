const assert=require("node:assert/strict");
// Run cargo build -p lc-server first. Requires local Chrome and playwright-core.
// This test adds and deletes three synthetic images in the disposable fixture.
const {chromium}=require("playwright-core");
const path=require("node:path");
const wt=path.resolve(__dirname,"../.."), dest=process.env.LC_SHOTS;
const opts={gpu:true};
const shot=async(p,name)=>{ if(dest)await p.screenshot({path:path.join(dest,name+".png")}); };
async function verify(p, port) {
 assert(Number.isInteger(port)&&port>1024&&port<=65535);
 const base="http://127.0.0.1:"+port;
 const check=await p.request.get(base+"/api/portraits");
 assert.deepEqual(await check.json(),{ids:[]},"needs a fresh, empty test library");
 await p.route('**/*',route=>{
   const u=new URL(route.request().url());
   if(u.origin!==base)return route.abort();
   if(u.pathname.startsWith('/api/')&&!/^\/api\/(portraits|roles|meetings|theme|engines|aloud|topics)(\/|$)/.test(u.pathname))return route.fulfill({json:{}});
   if(route.request().method()!=='GET'&&!u.pathname.startsWith('/api/portraits'))return route.fulfill({json:{}});
   return route.continue()
 });
 await p.goto(base+'/');
 await p.locator('.home-card').first().waitFor();
 await p.locator('.home-card').first().click();
 await p.locator('.lc-portraits summary').click();
 const file=p.locator('.lc-portraits input[type="file"]');
 const pics=await p.evaluate(()=>['A','B','C'].map((letter,i)=>{
   const c=document.createElement('canvas');c.width=200;c.height=200;const x=c.getContext('2d');
   x.fillStyle=['#194566','#344383','#164354'][i];x.fillRect(0,0,200,200);x.fillStyle="#eefcff";x.textAlign="center";x.font="bold 120px monospace";x.fillText(letter,100,139);
   return c.toDataURL().split(',')[1];
 }));
 await file.setInputFiles(pics.map((data,i)=>({name:'test-'+i+'.png',mimeType:'image/png',buffer:Buffer.from(data,'base64')})));
 await p.waitForFunction(()=>document.querySelectorAll('.portrait-cell img').length===3&&!document.querySelector('.lc-portraits button').disabled);
 await shot(p,'meeting-library');
 await p.reload();await p.locator('.home-card').first().click();await p.locator('.lc-portraits summary').click();
 await p.waitForFunction(()=>document.querySelectorAll('.portrait-cell img').length===3);
 p.once('dialog',d=>d.accept());await p.locator('.portrait-cell button').first().click();
 await p.waitForFunction(()=>document.querySelectorAll('.portrait-cell img').length===2);
 await p.route('**/tests/fixtures/view.json',r=>{
   const f=JSON.parse(require('fs').readFileSync(wt+'/L-Council/web/tests/fixtures/view.json'));
   let n=0;
   for(const x of f.meeting.seats)if(x.role.id==='expert'){x.role.id='test-'+n++;x.role.picture='test'}
   return r.fulfill({json:f});
 });
 await p.route('**/api/roles/test-*/picture',r=>r.fulfill({body:Buffer.from(pics[+r.request().url().split('test-')[1].split('/')[0]],'base64'),contentType:'image/png'}));
 await p.goto(base+'/?mock&meeting=m0sample');
 await p.evaluate(()=>LoreTheme.show('shibuya'));

 await p.locator('.seat .orb').first().waitFor();
 await p.waitForTimeout(1300);
 console.log('world',await p.locator('#stage').getAttribute('class'),'seats',await p.locator('.seat').count());
 await shot(p,'meeting-stage');
 if(opts.gpu) {
   await p.waitForFunction(()=>document.querySelectorAll('.seat .orb img').length>=3);
   for(const n of ['2','3','0','1']){
    await p.selectOption('.scene-picker',n);await p.waitForTimeout(1150);
    assert.equal(await p.locator('#stage.playing').count(),n==='0'?0:1);
    await shot(p,'meeting-scene-'+n);
   }
 }

 await p.locator('.seat[data-id="echo"] .orb').first().click();await p.waitForTimeout(400);
 await shot(p,'meeting-echo');await p.keyboard.press("Escape");
 assert.ok(await p.locator('.echo-pop').isHidden());
 for(const width of [1366,1024,900]){
   await p.setViewportSize({width,height:Math.round(width*.71)});
   await p.waitForTimeout(450);
   const covered=await p.locator('.seat .orb').evaluateAll(nodes=>nodes.flatMap(btn=>{
    const r=btn.getBoundingClientRect(),x=r.x+r.width/2,y=r.y+r.height/2;
    const hit=document.elementFromPoint(x,y);return (btn.contains(hit)||!r.width)?[]:[btn.title+' '+hit?.className]
   }));
   assert.deepEqual(covered,[],String(width));
   if(covered.length||width===1024)await shot(p,'stage-'+width);
 }
 if(opts.gpu){
   const input=p.locator("#say");
   await input.fill("未送出");
   const supported=await p.locator("#game").evaluate(canvas=>{
     window.lossTest=canvas.getContext("webgl2")?.getExtension("WEBGL_lose_context");
     if(!window.lossTest)return false;
     window.lossTest.loseContext();return true;
   });
   if(supported){
     await p.locator('#stage[data-fallback="true"]:not(.playing)').waitFor();
     await p.waitForTimeout(300);
     await p.evaluate(()=>window.lossTest.restoreContext());
     await p.locator('#stage.playing:not([data-fallback])').waitFor();
     assert.equal(await input.inputValue(),"未送出");
     assert.equal(await p.locator("#stage canvas#game").count(),1);
   }
   await input.fill("");
 }
 await p.setViewportSize({width:880,height:700});await p.waitForTimeout(520);
 await shot(p,'meeting-narrow');
 assert.equal(await p.locator('#stage.playing').count(),0);
 await p.setViewportSize({width:1600,height:920});
 await p.goto(base+'/?mock&meeting=m0sample&second=0');await p.evaluate(()=>LoreTheme.show('shibuya'));
 await p.locator('.seat .orb').first().waitFor();await p.waitForTimeout(1300);
 await shot(p,'meeting-solo');
 if(opts.gpu)assert.equal(await p.locator('#stage.playing').count(),1);
}

(async()=>{
 const fs=require("node:fs");
 const root=fs.mkdtempSync(path.join(require('node:os').tmpdir(),'lc-scenes-'));
 const server=require('node:child_process').spawn(path.join(wt,'L-Council/target/debug/lc-server'),[],{
   env:{...process.env,PORT:"0",LORECOUNCIL_ALONE:"1",LOREFORGE_NO_KEYCHAIN:"1",
    LOREFORGE_PRIVATE:root,LORECOUNCIL_DATA:path.join(root,'data'),LORECOUNCIL_CACHE:path.join(root,'cache')},
   stdio:['ignore','pipe','pipe']
 });
 let b;
 try {
  const port=await new Promise((resolve,reject)=>{
   const timer=setTimeout(()=>reject(Error("Local test server did not start")),15000);
   const done=v=>{clearTimeout(timer);resolve(v)};
   // stderr may be split mid-address or mid-port. Wait for the complete line.
   const lines=require("node:readline").createInterface({input:server.stderr});
   lines.on("line",line=>{
    const m=/L-Council on http:\/\/127\.0\.0\.1:(\d+)$/.exec(line);
    if(m)done(Number(m[1]));
   });
   server.stdout.resume();
   server.once("exit",(code,signal)=>{clearTimeout(timer);reject(Error("Server exited: "+(signal||code)))});
   server.on("error",e=>{clearTimeout(timer);reject(e)});
  });
  b=await chromium.launch({channel:"chrome",headless:true});
  const p=await b.newPage({viewport:{width:1560,height:960},serviceWorkers:'block'});
  const errors=[];
  p.on("pageerror",e=>errors.push(e.message));
  await verify(p, port);
  assert.deepEqual(errors,[]);
 } finally {
  await b?.close();
  server.kill();
  fs.rmSync(root,{recursive:true,force:true});
 }
})().catch(e=>{console.error(e);process.exitCode=1});
