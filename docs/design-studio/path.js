"use strict";
const by=id=>document.getElementById(id);
const btn=(label,a,is=false)=>`<button data-cmd="${a}" aria-pressed="${is}">${label}</button>`;
function pop(title,body){
 by("heading").textContent=title; by("content").innerHTML=body;
 by("popup").showModal();
}
by("done").onclick=()=>by("popup").close();
by("appearance").onclick=()=>{
 pop("沿用整體顏色 · 只改試作",'<div id="pick"></div>');
 LoreTheme.picker(by("pick"));
 by("pick").addEventListener("click",e=>{if(e.target.closest("button"))by("popup").close()});
};
by("help").onclick=()=>pop("試一次研究工作",`
 <h3>Council　看發言者與桌面的距離</h3>
 <p>在寬螢幕切換 V0 到 V3，按 1、2、3 換人。P 開關 Echo，Q 找書記。從 Echo 選「找這次的量測」，再把檔案帶回 Echo 自己看。兩個投影、轉桌和四個固定席位沿用現有會議室。小於 900 px 時原版改為單排座位。</p>
 <h3>Shelf　從記得的位置開始</h3>
 <p>從「研究」進到「街樹」和「圖表」。打開比較圖，再看相關知識。切到 Brain 時會保留剛才的路徑，按「上一步」可返回。</p>
 <h3>Brain　從用途反查原件</h3>
 <p>在 Brain 找「比較」，看同一種方法用過哪些檔案。選來源回 Shelf，再按用途擴大至所有位置。</p>
 <h3>整合　先試著一起看</h3>
 <p>把兩個散落的圖表資料夾合在同一個檢視。辨認同名異檔與相同內容，保留原位置。資料只保留到重整。</p>
 <p>全部是合成範例與預寫回應。沒有存取磁碟目錄、真實 Echo 或雲端。留位是尺寸示意。</p>`);
const stage=by("room");
const seats=[["scribe","書記"],["search","搜尋"],["expert","研究設計"],["expert","統計"],["expert","敘事"],["user","使用者"],["echo","Echo"]].map(([kind,name],i)=>({kind,name,id:kind==="expert"?"a"+i:kind}));
const utterances=[
 "記錄一下。先把結論限在這兩條街，其他街區留待驗證。",
 "這是示範會議，沒有進行外部搜尋。",
 "兩條街的樹冠覆蓋率不同，但街道方向也不同。你想先控制哪一項？",
 "這個差值只來自一個下午。建議把不同時段的量測放在一起比較。",
 "讓讀者先看見兩個街段的差值，再交代我們還無法推論的部分。",
 "先寫我們觀察到什麼，再講限制。"
];
let accepted=false;
function speak(i,text){

 const copy="At 14:00, the shaded block was 1.8 °C cooler than the comparison block.";
 const limit=" The two blocks also differed in orientation.";
 room.render({
  seats:seats.map((s,j)=>({...s,speaking:i===j})),
  speech:{name:seats[i]?.name||"我",text:text||utterances[i]},
  main:{head:["投影","Results　/　街樹與地表溫度"],parts:[{text:copy},{text:accepted?limit:" This confirms that canopy cover reduces temperature across the city.",mark:true}]},
  second:{head:["修訂提案",accepted?"已套用至範例":"範例 · 尚未寫入"],text:copy+limit,why:"只描述這兩個街段。",actions:[{label:accepted?"復原":"套用至範例",primary:true,run:()=>{accepted=!accepted;speak(0,accepted?"已更新示範段落。":"已還原原句。")}}]}
 });
 stage.style.setProperty("--side",i<3?-1:i>3?1:0);
}
const room=Room.mount(stage,{
 pick:id=>speak(seats.findIndex(s=>s.id===id)),
 say:t=>speak(-1,t),search:()=>speak(1),
 echoChat:async()=>({reply:"示範建議　先找同時段的量測。在 Shelf 選「研究 → 街樹 → 實驗」，可以找到原始記錄。"}),
 shareFile:()=>pop("只試操作", "<p>這裡不會開啟或傳送檔案。</p>")
});
by("echoButton").onclick=()=>stage.querySelector('[data-id="echo"] .orb')?.click();
const count=(n,f)=>Array.from({length:n},(_,i)=>f(i)).join("");
// A perspective shell around the existing projection. Three depth planes use the same vanishing point.
function shell(){
 const shell=document.createElementNS("http://www.w3.org/2000/svg","svg");
 shell.id="chamber";shell.setAttribute("aria-hidden","true");
 shell.setAttribute("viewBox","0 0 1440 820");shell.setAttribute("preserveAspectRatio","none");
 const hull=`<path fill="url(#alloy)" d="M0 0H321L219 92 160 365 40 496H0Z"/>
 <path d="M0 0H309L200 83 143 355 0 466Z" fill="var(--bg)"/>
 <g class="city">${count(21,i=>{
  const x=(i*67)%230,y=90+(i*97)%236;
  return `<g transform="translate(${x} ${y})"><path d="M0 335V0L14 -8 26 1V335Z" fill="var(--bg)" stroke="var(--accent-2)" stroke-opacity=".35"/>
  <path d="M14 -8V335 M6 0V-27" stroke="var(--accent-text)" opacity=".45"/>
  ${count(21,j=>`<path d="M2 ${j*10+6}h8m6 0h4" stroke="var(--accent-${i%2+2})" stroke-width="2" opacity="${((j+2)*(i+1)%7)/8}"/>`)}</g>`;
 })}</g>
 <path d="M-40 496L152 355 209 84 326 -6 M-10 510L169 366 227 93 355 -5" fill="none" stroke="url(#alloy)" stroke-width="17"/>
 <path d="M-40 495L155 354 212 85 332 -6" fill="none" stroke="var(--accent-2)" stroke-width="2"/>
 <path d="M10 0L88 112 65 326 -8 383" fill="none" stroke="url(#alloy)" stroke-width="19"/>
 <path d="M10 5L85 116 76 204M149 340l26 -120" stroke="var(--accent)" stroke-width="4" fill="none" class="lit"/>
 ${count(12,i=>`<path d="M${184-i*2} ${116+i*10}l8 -5" stroke="var(--accent-3)" stroke-width="3"/>`)}
 <path d="M0 690L165 649 344 748 490 820H0Z" fill="url(#alloy)" opacity=".75"/>
 <path d="M0 702L162 660 342 756M0 751L120 707 318 820" fill="none" stroke="var(--accent-2)" opacity=".85"/>`;
 shell.innerHTML=`<defs>
 <linearGradient id="alloy" x2=".8" y2="1"><stop stop-color="var(--line-strong)"/><stop offset=".33" stop-color="var(--panel)"/><stop offset=".49" stop-color="var(--line-strong)"/><stop offset=".5" stop-color="var(--bg)"/><stop offset="1" stop-color="var(--surface)"/></linearGradient>
 <linearGradient id="night" x2="0" y2="1"><stop stop-color="var(--bg)"/><stop offset=".68" stop-color="var(--accent-3-soft)"/><stop offset="1" stop-color="var(--accent-2-soft)"/></linearGradient>
 <g id="port">${hull}</g></defs>
 <rect width="1440" height="570" class="city" fill="url(#night)"/>
 <g class="parallax"><use href="#port"/><use href="#port" transform="translate(1440 0) scale(-1 1)"/></g>
 <g fill="none" stroke="var(--accent-2)">
 ${count(18,j=>`<path d="M720 434L${j*192-912} 830" opacity=".13"/>`)}
 ${count(12,j=>`<path d="M0 ${526+j*j*2.4}H1440" opacity=".13"/>`)}
 </g>`;
 by("world").before(shell);
 const under=document.createElementNS(shell.namespaceURI,"svg");
 under.id="dais";under.setAttribute("viewBox","0 0 1440 820");under.setAttribute("preserveAspectRatio","none");under.setAttribute("aria-hidden","true");
 under.innerHTML=`<path d="M43 562a677 135 0 0 0 1354 0v48a677 135 0 0 1-1354 0Z" fill="url(#alloy)"/>
 ${count(4,i=>`<path d="M43 ${568+i*12}a677 135 0 0 0 1354 0" stroke="var(--accent-2)" stroke-opacity="${i===0?.92:.35}" fill="none" stroke-width="${i===0?3:1}"/>`)}
 ${count(97,j=>{const a=j*Math.PI/96;return `<path d="M${720+677*Math.cos(a)} ${578+135*Math.sin(a)}v${j%3?7:18}" stroke="var(--accent-2)" opacity="${j%3?.25:.8}" stroke-width="2"/>`})}`;
 by("world").prepend(under);
}
shell();
function level(v){
 stage.dataset.level=v;
 document.querySelectorAll("[data-art]").forEach(b=>b.setAttribute("aria-pressed",b.dataset.art===String(v)));
}
level(2);
by("versions").onclick=e=>{if(e.target.dataset.art)level(+e.target.dataset.art)};
speak(2);

// Synthetic placements only. A file can have several locations, and a folder is never inferred from a tag.
const files=[
 ["研究/街樹/圖表/比較圖.svg","a","比較 論文","樹蔭與日照兩個街段的溫度差。","雙組比較"],
 ["研究/街樹/圖表/街段配置.svg","b","方法 論文","配對兩條街的測量位置。","配對設計"],
 ["研究/街樹/實驗/下午量測.csv","c","原始資料","相同時刻，地表相差 1.8 °C。","配對設計"],
 ["研究/街樹/草稿/結果.tex","d","論文","結果與研究限制。","限縮結論"],
 ["舊專案/樹蔭/插圖/比較圖.svg","e","比較 投影片","清晨資料，只用在口頭報告。","雙組比較"],
 ["舊專案/樹蔭/插圖/測點.svg","b","方法 論文","配對兩條街的測量位置。","配對設計"],
 ["舊專案/樹蔭/插圖/風向圖.svg","f","","風向與街道方向。",""],
 ["研究/快取/圖表/延遲.svg","g","比較 論文","開關快取兩組的延遲。","雙組比較"],
 ["研究/快取/實驗/結果.csv","h","原始資料","同一份請求序列。","配對設計"]
].map(([path,digest,tags,desc,link],id)=>({id,path,digest,tags:tags?tags.split(" "):[],desc,link,folder:path.slice(0,path.lastIndexOf("/")),name:path.split("/").pop()}));
const entries=[
 ["雙組比較","圖表","兩組放在同一刻度。先說對照條件，接著報差值與單位。","比較 圖表 結果"],
 ["配對設計","概念","同一時間或同一批輸入下，比較兩種條件。","方法 比較 實驗"],
 ["限縮結論","寫作","把適用範圍寫進主張，留出尚未測量的條件。","論文 寫作 討論"]
];
const folders=["研究/街樹/圖表","舊專案/樹蔭/插圖"];
const allTags=[...new Set(files.flatMap(f=>f.tags))];
const blank=()=>({folder:"",q:"",tag:"",id:null,union:false});
let loc=blank(), pane="room", brain={i:0,q:""}, historyStack=[], echoOpen=false, combined=false,mode="list";

const inRange=f=>loc.union?folders.includes(f.folder):!loc.folder||f.path.startsWith(loc.folder+"/");
const words=(str,query)=>query.trim().toLowerCase().split(/\s+/).every(s=>str.toLowerCase().includes(s));
const hit=f=>words([f.path,f.desc,...f.tags].join(" "),loc.q)&&(!loc.tag||f.tags.includes(loc.tag));
function remember(){
 historyStack.push({pane,loc:{...loc},brain:{...brain},mode});
}
function visit(target,record=true){
 if(record&&target!==pane)remember();
 pane=target;
 stage.hidden=by("cnav").hidden=target!=="room";
 by("library").hidden=!stage.hidden;
 for(const el of document.querySelectorAll("[data-tab]"))el.setAttribute("aria-pressed",el.dataset.tab===target);
 if(target!=="room")paint();
}
by("sections").onclick=e=>{if(e.target.dataset.tab)visit(e.target.dataset.tab)};
const dirBtn=path=>btn(icon("folder").outerHTML+(path.split("/").pop()||"全部位置"),"dir:"+path,path===loc.folder&&!loc.union);
const source=f=>btn(`<span><b>${f.name}</b><small>${f.folder}</small></span>↗`,"file:"+f.id);
function shelf(){
 const base=files.filter(inRange);
 const items=base.filter(hit);
 const dirs=[...new Set(base.map(f=>f.folder.slice(loc.folder?loc.folder.length+1:0).split("/")[0]).filter(Boolean))];
 const flat=loc.union||loc.q||loc.tag;
 const visible=items.filter(f=>flat||f.folder===loc.folder);
 const crumbs=loc.union?btn("所有位置","dir:")+" / 街樹圖表（合併檢視）":dirBtn("")+loc.folder.split("/").filter(Boolean).map((s,i,arr)=>" / "+dirBtn(arr.slice(0,i+1).join("/"))).join("");
 const f=files[loc.id];
 const filters=allTags.map(t=>{
   const n=base.filter(x=>x.tags.includes(t)&&words([x.path,x.desc,...x.tags].join(" "),loc.q)).length;
   return n||loc.tag===t?btn(t+" "+n,"tag:"+t,loc.tag===t):"";
 }).join("");
 return `<div class="tools crumbs">${crumbs}</div>
 <div class="finder"><div class="tree"><small>位置</small>${["研究","研究/街樹","研究/快取","舊專案"].map(dirBtn).join("")}
 ${combined?btn("街樹圖表","union",loc.union):""}<small>用途與標籤</small>${filters||"無可用標籤"}</div>
 <section class="rows"><div class="tools"><b>${flat?items.length+" 個位置":"目前資料夾"}</b>
 <span class="grow"></span>${loc.tag?btn(loc.tag+" ×","tag:"+loc.tag,true):""}${loc.folder||loc.union?btn("擴大到所有位置","expand"):""}</div>
 ${flat?"":dirs.map(d=>dirBtn((loc.folder?loc.folder+"/":"")+d)).join("")}
 ${visible.map(x=>btn(`${icon("file").outerHTML}<span><b>${x.name}</b><small>${x.folder}　·　${x.tags.join(" / ")||"未標記"}</small></span>`,"select:"+x.id,loc.id===x.id)).join("")}
 ${items.length?"":'<p>這個範圍沒有結果。可移除標籤或擴大到其他位置。</p>'}
 </section>
 <section class="inspect">${f?`<small>檔案位置</small><h2>${f.name}</h2><p>${f.path}</p><p>${f.desc}</p>
 <div class="tools">${btn("回所在資料夾","file:"+f.id)}${btn(mode==="near"?"收起鄰近":"看鄰近","near",mode==="near")}${btn("帶回 Echo 自己看","bring",true)}</div>
 ${mode==="near"?neighbors(f):""}
 ${f.link?`<small>Brain　·　相關知識</small>${btn(f.link+" →","know:"+entries.findIndex(r=>r[0]===f.link))}`:""}
 ${files.filter(y=>y.id!==f.id&&y.digest===f.digest).map(y=>"<small>相同內容的其他位置</small>"+source(y)).join("")}`:
 `<small>目前範圍</small><h2>${loc.union?"街樹圖表":loc.folder||"全部位置"}</h2>
 <p>${base.length} 個檔案位置・含子資料夾</p>${btn("查看兩個圖表資料夾","merge")}`}</section></div>`;
}
function neighbors(f){
 const adjacent=files.filter(y=>y.id!==f.id&&(y.folder===f.folder||f.link&&y.link===f.link)).slice(0,4);
 return `<small>鄰近　·　按關係跳轉</small>${adjacent.map(y=>btn((y.folder===f.folder?"同資料夾":"同一知識")+" · "+y.name,"file:"+y.id)).join("")||"沒有其他相鄰檔案"}`;
}
function knowledge(){
 const matches=entries.map((r,i)=>({r,i})).filter(({r})=>words(r.join(" "),brain.q));
 const selected=matches.find(({i})=>i===brain.i)||matches[0];
 if(!selected)return "<h2>沒有符合的知識</h2><p>試試「比較」、「限制」或「實驗」。</p>";
 const [name,type,body,tags]=selected.r;
 return `<div class="crumbs">知識中樞　/　${type}　/　${name}</div>
 <div class="finder"><div class="tree"><small>相關知識</small>${matches.map(({r,i})=>btn(r[0],"entry:"+i,i===selected.i)).join("")}</div>
 <section class="rows"><small>${type}</small><h2>${name}</h2><p>${body}</p>
 <div class="tools">${tags.split(" ").map(t=>btn(t,"facet:"+t)).join("")}</div>
 <small>用在這一步</small><p>${["Results　選擇比較圖與圖說","Methods　檢查實驗條件","Discussion　交代限制"][selected.i]}</p></section>
 <section class="inspect"><small>Shelf　·　回查原件</small>${files.filter(x=>x.link===name).map(source).join("")}</section></div>`;
}
function merge(){
 const joined=files.filter(x=>folders.includes(x.folder));
 return `<div class="merge"><small>歸位前　/　範例預覽</small><h2>兩份圖表，一起看</h2>
 <p>${folders.join("　＋　")}</p>
 <div class="tools"><b>${joined.length} 個位置　·　${new Set(joined.map(f=>f.digest)).size} 份內容</b><span class="grow"></span>${btn(combined?"開啟合併檢視 →":"試用合併檢視","combine",true)}${combined?btn("取消合併檢視","split"):""}</div>
 ${joined.map(x=>{const dupe=joined.find(y=>y.id!==x.id&&y.digest===x.digest),clash=joined.find(y=>y.name===x.name&&y.digest!==x.digest);
 return `<div class="checkline">${source(x)}<span>${dupe?"相同內容 · 保留兩個位置":clash?"同名異檔 · 分開顯示":"僅此一份"}</span></div>`}).join("")}
 <p>只建立暫時檢視。沒有搬移、更名、刪除檔案，也不會套用歸位規則。</p></div>`;
}
function paint(){
 by("term").hidden=by("clearAll").hidden=pane==="merge";
 const q=pane==="brain"?brain.q:loc.q;
 if(by("term").value!==q)by("term").value=q;
 by("term").placeholder=pane==="brain"?"找知識、概念或用途":"找名稱、路徑、用途或內容";
 by("prev").disabled=!historyStack.length;
 by("panel").innerHTML=pane==="shelf"?shelf():pane==="brain"?knowledge():merge();
 by("desk").classList.toggle("withEcho",echoOpen);
 by("seat").setAttribute("aria-pressed",echoOpen);
 by("echoSeat").innerHTML=echoOpen?`<div><small>L / ECHO　留位示意</small><h3>${pane==="merge"?"先一起看，不改原件":pane==="brain"?"要找用過這個方法的圖？":"只記得用途？"}</h3>
 ${pane==="merge"?btn("看合併結果","combine"):pane==="brain"?btn("找比較方法","facet:比較"):btn("跨資料夾找比較圖","suggest")}</div>`:"";
}
by("prev").onclick=()=>{
 if(!historyStack.length)return;
 const old=historyStack.pop();
 loc=old.loc;brain=old.brain;mode=old.mode;
 if(!combined)loc.union=false;
 visit(old.pane,false);
};
by("term").oninput=e=>{
 if(pane==="brain")brain.q=e.target.value;
 else {loc.q=e.target.value;loc.id=null}
 paint();
};
by("seat").onclick=()=>{echoOpen=!echoOpen;paint()};
by("clearAll").onclick=()=>{
 remember();
 if(pane==="brain")brain.q="";
 else loc=blank();
 paint();
};
by("desk").onclick=e=>{
 const b=e.target.closest("[data-cmd]");if(!b)return;
 const [a,arg]=b.dataset.cmd.split(":");
 remember();
 switch(a){
 case "dir":loc={...blank(),folder:arg};break;
 case "expand":loc={...loc,union:false,folder:"",id:null};break;
 case "tag":loc.tag=arg===loc.tag?"":arg;loc.id=null;break;
 case "select":loc.id=+arg;break;
 case "file":loc={...blank(),id:+arg,folder:files[+arg].folder};visit("shelf",false);return;
 case "near":mode=mode==="near"?"list":"near";break;
 case "know":brain={i:+arg,q:""};visit("brain",false);return;
 case "entry":brain.i=+arg;break;
 case "facet":brain.q=arg;break;
 case "merge":visit("merge",false);return;
 case "bring":{
   const file=files[loc.id];
   by("clipping").textContent="自己看 · 未分享　"+file.name+"　"+file.desc;
   by("release").hidden=false;
   visit("room",false);
   if(by("echo-pop").hidden)by("echoButton").click();
   return;
 }
 case "suggest":loc={...blank(),tag:"比較"};break;
 case "combine":case "union":combined=true;loc={...blank(),union:true};visit("shelf",false);return;
 case "split":combined=false;if(loc.union)loc=blank();break;
 }
 paint();
};
visit("room",false);

const tray=document.createElement("div");
tray.id="tray";
tray.innerHTML='<span id="clipping"></span><button id="lookup" class="btn">找這次的量測</button><button class="btn" id="release" hidden>移除</button>';
stage.querySelector(".echo-form").before(tray);
by("lookup").onclick=()=>{
 remember();
 loc={...blank(),folder:"研究/街樹/實驗",id:2};
 visit("shelf",false);
};
by("release").onclick=()=>{by("clipping").textContent="";by("release").hidden=true};
window.addEventListener("keydown",e=>{
 if(by("popup").open)e.stopImmediatePropagation();
},true);
