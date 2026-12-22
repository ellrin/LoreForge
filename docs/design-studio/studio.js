"use strict";
const groups = {
 B:["Brain","知識總覽","share",["神經環","突觸網","知識地形"],[
 "選右側分類，環段長度對應卡片數。最接近原有統計圖。","選一類亮起一群節點。每點代表一張卡，線條示意群組。","四個峰對應四類卡片。適合看全貌，精確值留在列表。"]],
 C:["Council","會議入口","spark",["全息圓桌","發言波形","議題矩陣"],[
 "切換會議類型，四個席位跟著改變。席位配置為示意。","切換模式，看看發言次序如何變成波形。波形採用合成訊號。","切換會議，查看四位成員如何分布在不同席位。"]],
 S:["Shelf","檔案探索","folder",["星軌","轉乘圖","立體書層"],[
 "選檔案移到軌道中心，查看同組素材。軌道表示關聯，沒有時間順序。","先選一個檔案，沿共用路徑找相鄰版本。","切換焦點看每層內容。堆疊強調檔案群組，較占空間。"]],
 P:["編輯器","日常寫作","pen",["單頁","大綱並排","原始碼對照"],[
 "點標題切換章節。正文可試打，適合長時間寫作。","選左側章節。保留導覽和格式列，犧牲部分紙面寬度。","在左側試改文字，右側即時預覽。只示範純文字，沒有編譯 LaTeX。"]],
 D:["討論論文","從證據到段落","book",["研究會議","證據推理","論證骨架","角色回合"],[
 "先聽成員意見，再決定這段能說到哪裡。","翻看兩組記錄，辨認缺少的證據，再決定是否補測。","點節點追溯主張，查看會連帶修改的句子。","兩回合試玩。由你決定敘事順序和結論強度。"]],
 F:["論文圖表","變數與實驗","chart",["方法流程","雙組對照","證據表"],[
 "沿步驟看輸入與輸出。點變數檢查它在文中的意思。","對照相同條件下的兩次量測。切換變數讓圖文同步標示。","由數值回查來源。這裡試選檢查工具，投稿配色由圖稿另行決定。"]],
 W:["寫書","章節規劃","listUl",["目錄排序","讀者提問","概念路徑"],[
 "用箭頭重排章節，檢查讀者會不會先看到還沒學過的概念。","從讀者問題切入，改寫問題後試看章節提要。","選一個目標，從最低限度的先備概念往前讀。"]]
};
const $ = id => document.getElementById(id);
const keys = Object.keys(groups), storageKey = "lore.design.preview.v1";
const glyph = name => icon(name).outerHTML;
const tag = (label,act,cls="",extra="") => `<button class="${cls}" data-do="${act}" ${extra}>${label}</button>`;
const pressed = yes => `aria-pressed="${!!yes}"`;
let saved={};
try { saved = JSON.parse(localStorage.getItem(storageKey)) || {}; } catch {}
const picks = {}, viewed={};
for(const k of keys) if(Number.isInteger(saved[k])&&groups[k][3][saved[k]]) picks[k]=saved[k];
let key, variant;
let paused=matchMedia("(prefers-reduced-motion: reduce)").matches;
function memo(){
 try{localStorage.setItem(storageKey,JSON.stringify(picks));}catch{}
}
const proposals = new Map();
function route(){
 if(key==="D")proposals.set(variant,{decision,draft});
 const match = location.hash.match(/^#([BCSPDFW])([1-4]?)$/);
 key=match?.[1]||"B";
 variant=Number(match?.[2] || 0)-1;
 if(!groups[key][3][variant]) variant=viewed[key]??picks[key]??0;
 if(key==="D")({decision,draft}=proposals.get(variant)??{decision:"",draft:""});
 viewed[key]=variant;
 chromeUI();
 preview();
}
function chromeUI(){
 const [name,title,,options,caps]=groups[key];
 $("nav").innerHTML=keys.map((k,i)=>(i===0?"<small>空間美術</small>":i===3?"<small>寫作體驗</small>":"")+
   tag(glyph(groups[k][2])+groups[k][0]+`<span class="grow"></span><em>${picks[k]!=null?k+(picks[k]+1):""}</em>`,"nav"+k,"",pressed(k===key))).join("")+'<small class="offline">離線試選 · 合成資料</small>';
 $("title").textContent=(keys.indexOf(key)<3?name+"　":"")+title;
 $("variants").innerHTML=options.map((t,i)=>tag(`<em>${key}${i+1}</em> ${t}${picks[key]===i?glyph("check"):""}`,"variant"+i,"",pressed(i===variant))).join("");
 $("caption").textContent=caps[variant];
 $("select").innerHTML=(picks[key]===variant?"取消選取":"選這款")+"　"+key+(variant+1);
 $("select").setAttribute("aria-pressed",String(picks[key]===variant));
 $("basket").innerHTML=glyph("check")+"我的選擇 "+Object.keys(picks).length+"/7";
 $("motion").hidden=!"BCS".includes(key);
 $("motion").textContent=paused?"開啟動態":"暫停動態";
 document.body.classList.toggle("still",paused);
 $("next").textContent=key==="W"?"查看選擇 →":groups[keys[keys.indexOf(key)+1]][0]+" →";
}
function preview(){
 $("preview").innerHTML="BCS".includes(key)?scene(key,variant):writing(key,variant);
 if(key==="P"||key==="W")bindInputs();
}
function go(k,n){location.hash=k+((n??viewed[k]??picks[k]??0)+1)}
window.addEventListener("hashchange",route);
$("select").onclick=()=>{if(picks[key]===variant)delete picks[key];else picks[key]=variant;memo();chromeUI()};
$("motion").onclick=()=>{paused=!paused;chromeUI()};
$("next").onclick=()=>key==="W"?summary():go(keys[keys.indexOf(key)+1]);
const dialog=$("modal");
$("close").onclick=()=>dialog.close();
function openModal(title,html){
 $("heading").textContent=title;
 $("body").innerHTML=html;
 if(!dialog.open)dialog.showModal();
 dialog.scrollTop=0;
}
$("palette").onclick=()=>{
 openModal("整體顏色",'<p>沿用 LoreTheme，這裡只變更試選頁。</p><div id="picker"></div>');
 LoreTheme.picker($("picker"));
 $("picker").addEventListener("click",e=>{if(e.target.closest("button"))dialog.close()});
};
$("plan").onclick=()=>openModal("設計計劃書",`
<p>先選工作方式，再選各個空間的樣子。七組可混搭，也能留白。</p>
<h3>01　保留什麼</h3><p>共用整體顏色、文件格式、快捷鍵與資料邊界。Brain 延續分類統計，Council 保留四個入口，Shelf 延續焦點與鄰近檔案。三處美術分開決定。</p>
<h3>02　怎麼試</h3><p>同一組換款時會保留目前的範例內容。先試日常編輯，再進討論論文。用同一組數值演練「只報告觀測」和「補實驗」，看看哪種玩法最能讓你掌握論證。</p>
<h3>03　如何落地</h3><p>選定後先做一段 Results 的完整往返。你確認證據、修改提案、核對差異後才寫入，可復原。接著才逐個套用選定的空間美術，最後延伸到章節與全書。</p>
<h3>04　驗收</h3><p>檢查 20 套配色、減少動態、鍵盤操作、Word 與 LaTeX 回存。私人風格與檢索只留地端。推論出錯能取消，缺數值不代填。投稿輸出不跟著 UI 換色。</p>
<p>這裡只模擬操作，沒有接模型或檔案。只在瀏覽器記住選項和配色。可從「我的選擇」複製代碼。</p>`);
function summary(){
 const codes=keys.filter(k=>picks[k]!=null).map(k=>k+(picks[k]+1)).join(" · ");
 openModal("我的選擇",keys.map(k=>tag(`${groups[k][0]}<span class="grow"></span>${picks[k]==null?"未選":k+(picks[k]+1)+"　"+groups[k][3][picks[k]]}　→`,"nav"+k,"row")).join("")+
 `<p>點上方各列可以回去調整。只保留選項代碼。</p><input id="codes" readonly aria-label="選項代碼" value="${codes}" placeholder="還沒選取"><div class="line">${tag("複製代碼","copy","primary",codes?"":"disabled")}<span id="msg" role="status"></span></div>`);
}
$("basket").onclick=summary;
document.addEventListener("click",async e=>{
 const el=e.target.closest("[data-do]"); if(!el)return;
 const a=el.dataset.do;
 if(a.startsWith("nav")){const k=a.slice(3);if(dialog.open){dialog.close();go(k,picks[k])}else go(k);return}
 if(a.startsWith("variant")){go(key,+a.slice(7));return}
 if(a==="copy"){
   $("codes").select();
   try{await navigator.clipboard.writeText($("codes").value);$("msg").textContent="已複製"}
   catch{$("msg").textContent="已選取，按 ⌘C 或 Ctrl+C 複製"}return;
 }
 if(a.startsWith("focus"))focusIndex[key]=+a.slice(5);
 else if(!act(a))return;
 preview();
 if(e.detail===0)document.querySelector(`button[data-do="${a}"]`)?.focus();
});
route();
