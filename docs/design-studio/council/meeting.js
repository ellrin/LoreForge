"use strict";
const el=id=>document.getElementById(id);
const stage=el("stage"),dlg=el("options"),bar=el("bar");
const demo={speaking:2,hand:null,accepted:false,text:null};
const seats=[["scribe","書記"],["search","搜尋"],["expert","研究設計"],["expert","統計"],["expert","敘事"],["user","使用者"],["echo","Echo"]]
 .map(([kind,name],i)=>({kind,name,id:kind==="expert"?"a"+i:kind}));
const lines=[
 "會議記錄　比較兩個街段，保留量測時刻，暫時限縮結論。",
 "範例資料只有一個下午的量測，沒有其他時段可以比較。",
 "兩條街的樹冠覆蓋率不同，但街道方向也不同。你想先控制哪一項？",
 "這個差值只來自一個下午。建議把不同時段的量測放在一起比較。",
 "先讓讀者看到溫差，再交代街道方向和未控制的條件。",
 "我們只比較了兩條街，所以我會把結論留在這次觀測。"
];
function refresh(){
 const {speaking,hand,accepted,text}=demo;
 const first="At 14:00, the shaded block was 1.8 °C cooler than the comparison block. ";
 const old="This confirms that canopy cover reduces temperature across the city.";
 const limit="The two blocks also differed in orientation.";
 room.render({seats:seats.map((s,i)=>({...s,speaking:speaking===i,hand:hand===i?"想補充":null})),
  speech:{name:seats[speaking]?.name||"我",text:text??lines[speaking]},
  main:{head:["投影","Results　/　街樹與地表溫度"],text:accepted?limit:old,parts:[{text:first},{text:accepted?limit:old,mark:true}]},
  second:{head:["修訂提案",accepted?"已套用至範例":"尚未寫入"],text:first+limit,why:"只描述這兩個街段。",actions:[{label:accepted?"復原":"套用至範例",primary:true,run(){
    demo.accepted=!demo.accepted;say(0,demo.accepted?"已更新示範段落。":"已還原原句。")
  }}]}
 });
 el("hands").setAttribute("aria-pressed",hand!==null);
 window.invalidate3D?.();
}
function say(i,t=null){
 demo.text=t;demo.speaking=i;if(demo.hand===i)demo.hand=null;refresh();
}
const room=Room.mount(stage,{
 pick:id=>say(seats.findIndex(s=>s.id===id)),say:t=>say(-1,t),search:()=>say(1),
 echoChat:async()=>({reply:"僅供自己查看　下午量測.csv 顯示相差 1.8 °C。兩街方向不同，建議保留限制。"}),
 shareFile:()=>popup("試作範圍","<p>離線示範無法開啟或傳送檔案。</p>")
});
el("hands").onclick=()=>{demo.hand=demo.hand===null?(demo.speaking===3?4:3):null;refresh()};
el("echo").onclick=()=>stage.querySelector('[data-id="echo"] .orb')?.click();
function popup(title,html){el("body").innerHTML=html;el("title").textContent=title;dlg.showModal()}
el("close").onclick=()=>dlg.close();
el("appearance").onclick=()=>{popup("整體顏色",'<div id="theme"></div>');LoreTheme.picker(el("theme"));el("theme").addEventListener("click",e=>{if(e.target.closest("button"))dlg.close()})};
el("more").onclick=()=>{
 popup("會議操作",el("guide").innerHTML);
 el("quiet").checked=window.quiet;
 el("quiet").onchange=e=>{window.quiet=e.target.checked;window.invalidate3D()};
 el("full").onclick=()=>{dlg.close();stage.classList.add("full");window.invalidate3D()};
};
addEventListener("keydown",e=>{
 if(dlg.open){e.stopImmediatePropagation();return}
 if(e.key==="Escape"&&stage.classList.contains("full")){stage.classList.remove("full");window.invalidate3D();e.stopImmediatePropagation()}
},true);
function layout(){
 const single=el("layout").value==="solo";
 stage.dataset.layout=el("layout").value;
 stage.classList.remove("review");el("review").hidden=!single;el("review").textContent="看修訂";
 window.invalidate3D?.()
}
el("layout").onchange=layout;
el("review").onclick=()=>{el("review").textContent=stage.classList.toggle("review")?"看原文":"看修訂"};
function choose(n){
 stage.dataset.place=n;
 document.querySelectorAll("[data-room]").forEach(b=>b.setAttribute("aria-pressed",b.dataset.room===n));
 stage.classList.remove("full");
 window.invalidate3D?.()
}
el("places").onclick=e=>{if(e.target.dataset.room)choose(e.target.dataset.room)};
document.addEventListener("lore-theme",()=>window.invalidate3D?.());
window.quiet=matchMedia("(prefers-reduced-motion: reduce)").matches;
layout();choose("1");refresh();
stage.addEventListener("click",e=>{
 if(e.target.closest(".nm-row")&&!e.target.closest("kbd"))e.target.closest(".seat").querySelector(".orb").click();
});
