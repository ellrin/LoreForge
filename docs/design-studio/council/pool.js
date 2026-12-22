"use strict";
const library=el("library"),pool=new Map();
let pending=null,started=false,busy=false;
function eligible(){
 return seats.flatMap((s,i)=>s.kind==="expert"||(el("includeCrew").checked&&["search","scribe"].includes(s.kind))?[i]:[])
}
function shuffle(list){
 for(let i=list.length-1;i>0;i--){
  const j=Math.floor(Math.random()*(i+1));
  [list[i],list[j]]=[list[j],list[i]]
 }
 return list
}
function drawPool(){
 const available=shuffle([...pool.values()]),assignments=new Map();
 for(const i of shuffle(eligible()))if(available.length)assignments.set(i,available.pop());
 return assignments
}
function thumbnail(item){
 const cv=document.createElement("canvas");cv.width=cv.height=96;
 const w=item.width,h=item.height,d=Math.min(w,h);
 cv.getContext("2d").drawImage(item,(w-d)*.5,(h-d)*.2,d,d,0,0,96,96);
 return cv
}
function showDraw(){
 const count=eligible().length,missing=Math.max(0,count-pool.size);
 el("lineup").replaceChildren();
 for(const i of eligible()){
  const card=document.createElement("span");
  if(pending?.has(i))card.append(thumbnail(pending.get(i)));
  else card.append(icon("seatExpert"));
  card.append(seats[i].name);el("lineup").append(card)
 }
 el("poolCount").textContent="已加入 "+pool.size+" 張　·　本場 "+count+" 席";
 el("drawNote").textContent=missing?"還缺 "+missing+" 張，未分到圖片的席位會顯示角色圖示。":"每張圖最多使用一次，開會後固定到散會。";
 el("reroll").disabled=!pool.size||busy;
 el("reroll").textContent=pending?"重抽":"預抽";
 el("start").textContent=!pool.size?"用圖示開會":pending?"照此分配開會":"隨機分配並開會";
 for(const id of ["browse","folder","start","includeCrew"])el(id).disabled=busy;
}
function showPool(){
 pending=null;
 el("tray").replaceChildren();
 let order=0;
 for(const [key,item] of pool){
  const b=document.createElement("button");b.type="button";b.disabled=busy;
  b.title="從頭像庫移除第 "+(++order)+" 張";b.setAttribute("aria-label",b.title);
  b.append(thumbnail(item));
  b.onclick=()=>{pool.delete(key);item.close();el("poolNote").textContent="已從本頁移除，原檔保留";showPool()};
  el("tray").append(b)
 }
 showDraw()
}
async function addImages(list){
 if(busy||!list.length)return;
 busy=true;showPool();let errors=0,repeat=0;
 el("poolNote").textContent="正在本機讀取…";
 for(const file of list){
  if(!["image/png","image/jpeg","image/webp"].includes(file.type)||!file.size||file.size>5242880){errors++;continue}
  try{
   const digest=new Uint8Array(await crypto.subtle.digest("SHA-256",await file.arrayBuffer()));
   const key=digest.join(".");
   if(pool.has(key)){repeat++;continue}
   const original=await createImageBitmap(file);
   try{
    const ratio=Math.min(1,896/Math.max(original.width,original.height));
    const source=await createImageBitmap(original,{resizeWidth:Math.max(1,Math.round(original.width*ratio)),resizeHeight:Math.max(1,Math.round(original.height*ratio)),resizeQuality:"high"});
    pool.set(key,source)
   }finally{original.close()}
  }catch{errors++}
 }
 busy=false;
 el("poolNote").textContent=[repeat?"已略過 "+repeat+" 張重複圖":"",errors?errors+" 個檔案無法加入":""].filter(Boolean).join("　");
 showPool()
}
for(const [button,input] of [["browse","files"],["folder","directory"]]){
 el(button).onclick=()=>el(input).click();
 el(input).onchange=e=>{const list=Array.from(e.target.files);e.target.value="";addImages(list)}
}
for(const name of ["dragover","drop"])window.addEventListener(name,e=>e.preventDefault());
el("dropzone").ondragover=e=>{e.preventDefault();el("dropzone").classList.add("over")};
el("dropzone").ondragleave=()=>el("dropzone").classList.remove("over");
el("dropzone").ondrop=e=>{e.preventDefault();el("dropzone").classList.remove("over");addImages([...e.dataTransfer.files])};
el("includeCrew").onchange=()=>{pending=null;showDraw()};
el("reroll").onclick=()=>{pending=drawPool();showDraw()};
el("poolOpen").onclick=()=>{
 el("cancelPool").textContent=started?"返回本場":"先看會場";
 el("poolGuide").textContent=started?"準備下一場。返回本場會保留目前的分配。":"先放圖片。確認本場名單後，才會隨機配對。";
 el("poolNote").textContent="";showPool();library.showModal()
};
library.addEventListener("keydown",e=>e.stopPropagation());
el("cancelPool").onclick=()=>library.close();
el("start").onclick=async()=>{
 if(busy)return;
 const selected=pending||drawPool();
 // Own copies for this meeting. Removing a library image cannot change an active meeting.
 const copies=new Map();busy=true;showPool();
 try{
  for(const [i,image] of selected)copies.set(i,await createImageBitmap(image));
  if(!library.open){for(const img of copies.values())img.close();return}
  seats.forEach((seat,i)=>{
   if(["user","echo"].includes(seat.kind))return;
   const card=cards[i];
   card.source?.close();Object.assign(card,{source:copies.get(i)||null,x:50,y:20,zoom:100});
   project(i)
  });
  started=true;library.close();refresh()
 }catch{
  for(const img of copies.values())img.close();
  el("poolNote").textContent="圖片載入失敗，請重新選擇。"
 }finally{busy=false;showPool()}
};
el("poolOpen").click();
