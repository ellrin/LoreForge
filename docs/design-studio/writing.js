"use strict";
const sections=["Introduction","Methods","Results","Discussion"];
const prose=[
 "We examined whether caching would reduce latency when replaying the same request trace.",
 "We replayed a fixed request trace twice. Caching was disabled for the baseline and enabled for the comparison.",
 "For the tested trace, latency was 42 ms without caching and 31 ms with caching.",
 "Whether the observed difference extends to other request traces remains unknown."
];
const manuscript=prose.slice();
let chapter=2, tools=false, bold=false, round=0, seat=0, evidence=0, inspected=0, node=0, order=0, decision="", accepted="", draft="", symbol=2, goal=2;
const topics=["量測延遲","比較快取策略","解讀結果"];
const questions=["延遲是怎麼量的？","兩次測試只差在哪裡？","換一批請求，結果還成立嗎？"];
const answers=["以毫秒記錄請求到回應的時間。","固定請求序列，切換快取。","區分單次觀測與一般性的主張。"];
const sequence=[0,1,2];
const escapeText=s=>s.replaceAll("&","&amp;").replaceAll("<","&lt;").replaceAll(">","&gt;");
const selectChapter=()=>`<select id="chapter" aria-label="切換章節">${sections.map((s,i)=>`<option value="${i}" ${i===chapter?"selected":""}>${i+1}. ${s}</option>`).join("")}</select>`;
function paper(v){
 const t=escapeText(manuscript[chapter]);
 const format=tag("<b>B</b>","bold","",pressed(bold)+' aria-label="整段粗體"')+tag(glyph("undo"),"restore","",'aria-label="還原本節範例"');
 return `<div class="doc"><div class="bar line">${glyph("file")}<strong>Cache study</strong><div class="grow"></div>
 ${v===1?"":selectChapter()}${v===0?tag(glyph("text"),"tools","",pressed(tools)+' aria-label="顯示格式"'):""}${v===1||v===0&&tools?format:""}
 ${tag(glyph("spark")+"討論","discuss")}</div>
 <div class="sheets layout${v}">${v===1?'<aside>'+sections.map((s,i)=>tag(s,"ch"+i,"row",pressed(chapter===i))).join("")+"</aside>":v===2?`<div class="code"><code>\\section{${sections[chapter]}}</code><textarea id="source" aria-label="原始文字" maxlength="420">${t}</textarea></div>`:""}
 <div class="sheet"><small>${v===2?"PREVIEW":"RESEARCH ARTICLE"}</small><h2>${chapter+1}. ${sections[chapter]}</h2>
 <div id="text" ${v===2?"":'contenteditable="plaintext-only" role="textbox" aria-label="試寫正文"'} style="font-weight:${v!==2&&bold?700:400}">${t}</div>
 ${chapter===2?`<div class="tinyplot">${["Off","On"].map((s,i)=>`<div class="line">${s}<i style="width:${i?44:60}%"></i>${i?31:42} ms</div>`).join("")}</div><small>Fig. 2　Latency by cache state</small>`:""}
 </div></div></div>`;
}
const members=["審稿人","統計師","敘事編輯"];
const opinions=["兩次都用了同一份請求序列。我們有理由把結果推廣到其他負載嗎？","每個設定只有一個數值。差了 11 ms，但還不知道波動有多大。","先交代固定負載，再報告差異，讀者會更容易看出結論的範圍。"];
const facts=["E1　關閉快取，42 ms。","E2　開啟快取，31 ms。","只有一份請求序列，沒有重複量測。"];
function avatar(i){
 const shape=[
  '<path d="M5 28 18 5l13 23ZM5 28l13-8 13 8M18 5v15"/>',
  '<path d="M18 3 32 11v15l-14 7-14-7V11ZM4 11l14 8 14-8M18 19v14"/>',
  '<circle cx="18" cy="18" r="13"/><ellipse cx="18" cy="18" rx="6" ry="13"/><path d="M5 18h26"/>'
 ][i];
 return `<svg width="36" height="36" viewBox="0 0 36 36" fill="none" stroke="${col(i)}" stroke-width="1.4">${shape}</svg>`;
}
function conversation(v){
 const choices=tag("限於本次觀測","narrow","primary")+tag("補一組實驗","repeat");
 let play="";
 if(v===0)play=`<div class="line">${members.map((s,i)=>tag(avatar(i)+s,"seat"+i,"pill",pressed(seat===i))).join("")}</div><h3>${opinions[seat]}</h3>`;
 if(v===1)play=`<div class="clues">${["基準","快取","測試條件"].map((s,i)=>tag("<em>0"+(i+1)+" · "+s+"</em>"+(inspected&(1<<i)?facts[i]:"翻開記錄 ↗"),"fact"+i,"pill",pressed(i===evidence&&inspected))).join("")}</div>
 <p>${inspected===7?"線索齊了。哪一項限制會改變你的結論？":"翻看三份記錄，找出這次比較少了什麼。"}</p>`;
 if(v===2)play=`<div class="tree">${tag("E1 · E2","node0","pill",pressed(node===0))}<i></i>${tag("−11 ms","node1","pill",pressed(node===1))}<i></i>${tag("結論","node2","pill",pressed(node===2))}<span>摘要<br>討論</span></div>
 <h3>${["E1 與 E2 共用一份序列。更換任一量測，圖 2 和差值都要重算。","31 − 42 = −11 ms。若移除基準，摘要和結果都不能再報差值。","「在所有情境下」超出證據範圍。這個決定會影響 Results 和 Discussion。"][node]}</h3>`;
 if(v===3)play=round===0?`<div class="line">${avatar(2)}<small>01 / 02　敘事編輯</small></div><h3>翻開這頁，先讓讀者注意到什麼？</h3><div class="line">${tag("先看差值","outcome","primary")}${tag("先看測試條件","context")}</div>`:
 `<div class="line">${avatar(0)}<small>02 / 02　審稿人</small></div><h3>${order?"你先說了差值。":"你先說了測試條件。"}若換成另一種負載，還能這樣寫嗎？</h3>`;
 const pending=decision==="repeat"?"待補 P1　另選一份請求序列，固定硬體後重測兩組。":"只報告已觀測到的差異。";
 return `<div class="lab">
 <div class="line"><small>RESULTS　/　圖 2</small><span class="grow"></span>${tag("重來","reset")}</div>
 <p class="lead">快取能降低所有工作負載的延遲嗎？</p>
 <div class="line stats"><span>E1　關閉 <b>42 ms</b></span><span>E2　開啟 <b>31 ms</b></span></div>
 <section aria-live="polite">${decision?
 `<small>修訂預覽　·　可直接改寫</small><textarea id="draft" maxlength="600" aria-label="修訂預覽">${escapeText(draft)}</textarea><p>${pending}</p>
 <div class="line">${tag("回討論","back")}${tag("放入示範段落","accept","primary",draft.trim()?"":"disabled")}</div>`:
 play+(v===3&&!round?"":`<div class="line">${choices}</div>`)}</section>
 ${accepted&&manuscript[2]===accepted?`<div class="line"><strong>已更新範例 Results</strong>${tag("看段落 →","read")}${tag("復原","revert")}</div>`:""}
 </div>`;
}
const symbols=["t₀","t₁","Δt"],values=["42 ms","31 ms","−11 ms"];
function figures(v){
 const pick=i=>tag(symbols[i]+"　"+values[i],"sym"+i,"pill",pressed(i===symbol));
 let art;
 if(v===0)art=`<div class="line path"><b>相同請求</b> → <div>${pick(0)}${pick(1)}</div> → ${pick(2)}</div>`;
 if(v===1)art=`<div>${[0,1].map(i=>`<div class="line bars">${pick(i)}<i style="width:${i?39:53}%"></i></div>`).join("")}${pick(2)}</div>`;
 if(v===2)art=["E1　關閉快取","E2　開啟快取","E2 − E1　計算值"].map((s,i)=>`<div class="line ruled">${s}<span class="grow"></span>${pick(i)}</div>`).join("");
 return `<div class="lab"><small>FIG. 2　/　LATENCY</small><h2>快取與回應延遲</h2>${art}<p class="sentence">Latency changed from ${symbols.map((s,i)=>`<span class="${i===symbol?"hl":""}">${s} = ${values[i]}</span>`).join("~").replace("~"," to ").replace("~",", yielding ")}.</p><p aria-live="polite">${["t₀　對應 E1。關閉快取時的基準。","t₁　對應 E2。啟用快取後的量測。","Δt = t₁ − t₀。負值表示本次觀測較快。"][symbol]}</p></div>`;
}
function book(v){
 const missing=sequence.filter((i,j)=>i>0&&!sequence.slice(0,j).includes(i-1));
 let mode;
 if(v===0)mode=sequence.map((i,j)=>`<div class="line ruled"><em>0${j+1}</em>${topics[i]}<span class="grow"></span>${tag("↑","up"+j,"",`aria-label="上移${topics[i]}" ${j?"":"disabled"}`)}${tag("↓","down"+j,"",`aria-label="下移${topics[i]}" ${j===2?"disabled":""}`)}</div>`).join("")+
 `<p aria-live="polite">${missing.length?missing.map(i=>`「${topics[i]}」建議先讀「${topics[i-1]}」。`).join(""):"先備概念已按順序出現。"}</p>`;
 else mode=`<div class="line">${sequence.map(i=>tag(topics[i],"goal"+i,"pill",pressed(goal===i))).join("")}</div>`+
 (v===1?`<label>這一章要回答什麼？<input id="question" value="${escapeText(questions[goal])}" maxlength="90"></label><p id="outline"></p>`:
 `<h3>${topics.slice(0,goal+1).join("　→　")}</h3><p>${escapeText(questions[goal])}</p><p>${answers[goal]}</p>`);
 return `<div class="lab"><small>BOOK　/　章節規劃</small><h2>讀懂效能實驗</h2>${mode}</div>`;
}
function writing(k,v){return ({P:paper,D:conversation,F:figures,W:book})[k](v)}
function bindInputs(){
 if($("chapter"))$("chapter").onchange=e=>{chapter=+e.target.value;preview()};
 if($("source"))$("source").oninput=e=>$("text").textContent=manuscript[chapter]=e.target.value;
 if($("text"))$("text").oninput=e=>manuscript[chapter]=e.target.innerText;
 if($("question")){
  $("question").oninput=e=>{questions[goal]=e.target.value;$("outline").textContent=e.target.value?"開場提問　"+e.target.value+"　接著示範　"+answers[goal]:"請輸入讀者的問題。"};
  $("question").dispatchEvent(new Event("input"));
 }
}
document.addEventListener("input",e=>{
 if(e.target.id==="draft"){draft=e.target.value;document.querySelector('[data-do="accept"]').disabled=!draft.trim()}
});
let previous="";
function act(a){
 const i=+a.slice(-1);
 if(a.startsWith("ch"))chapter=i;
 else if(a.startsWith("sym"))symbol=i;
 else if(a.startsWith("goal"))goal=i;
 else if(a.startsWith("seat"))seat=i;
 else if(a.startsWith("node"))node=i;
 else if(a.startsWith("fact")){evidence=i;inspected|=1<<i}
 else if(a.startsWith("up")||a.startsWith("down")){
   const j=i+(a.startsWith("up")?-1:1);
   [sequence[i],sequence[j]]=[sequence[j],sequence[i]];
 }
 else switch(a){
 case "tools":tools=!tools;break;
 case "bold":bold=!bold;break;
 case "restore":manuscript[chapter]=prose[chapter];bold=false;break;
 case "discuss":go("D");return false;
 case "read":chapter=2;go("P");return false;
 case "outcome":case "context":order=+(a==="outcome");round=1;break;
 case "reset":seat=evidence=inspected=node=round=order=0;decision=draft="";break;
 case "narrow":case "repeat":
   decision=a;
   draft=(variant===3&&order?"Latency fell by 11 ms (42 to 31 ms) for the tested trace.":prose[2])+(a==="repeat"?" Performance on a second trace remains untested.":"");
   break;
 case "back":decision="";break;
 case "accept":previous=manuscript[2];accepted=manuscript[2]=draft;decision="";break;
 case "revert":manuscript[2]=previous;accepted="";break;
 default:return false;
 }
 return true;
}
