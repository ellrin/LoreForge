// User-selected pictures stay in the current page. Empty seats use shared line icons.
"use strict";
const cards=seats.map(()=>({image:null,source:null,x:50,y:20,zoom:100}));
let generation=0;
function project(i){
 const card=cards[i], cv=document.createElement('canvas');
 cv.width=cv.height=448;
 const ctx=cv.getContext('2d'),image=card.source||card.image;
 if(!image)return;
 const crop=Math.min(image.width,image.height)*100/card.zoom;
 ctx.drawImage(image,(image.width-crop)*card.x/100,(image.height-crop)*card.y/100,crop,crop,0,0,448,448);
 // The preview drops metadata. The original room receives the same crop as the 3D projector.
 seats[i].portrait=cv;
 seats[i].picture=card.source?cv.toDataURL():null;
 window.invalidate3D();
}
["notebook","search","seatExpert","chart","pen","seatUser","spark"].forEach((key,i)=>{
 const glyph=new Image();
 glyph.onload=()=>{
  const cv=document.createElement("canvas");cv.width=cv.height=448;
  cv.getContext("2d").drawImage(glyph,99,99,250,250);
  cards[i].image=cv;
  if(!cards[i].source){project(i);refresh()}
 };
 const svg='<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="250" height="250" fill="none" stroke="white" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.2">'+ICONS[key]+'</svg>';
 glyph.src="data:image/svg+xml,"+encodeURIComponent(svg);
});
stage.dataset.projection="holo";
const panel=el("faces");
const seatIndex=()=>Number(el("which").value);
seats.forEach((s,i)=>el("which").add(new Option(s.name,i)));
function updateControls(){
 const card=cards[seatIndex()];
 for(const key of ["zoom","x","y"]){el(key).value=card[key];el(key).disabled=!card.source}
 el("message").textContent=card.source?"使用自選圖片":"尚未選圖";
 el("restore").disabled=!card.source
}
el("portraits").onclick=()=>{
 el("which").value=demo.speaking>=0?demo.speaking:2;
 updateControls();panel.showModal()
};
el("which").onchange=()=>{generation++;updateControls()};
panel.onclose=()=>{generation++;el("photo").value="";refresh()};
el("done").onclick=()=>panel.close();
panel.addEventListener("keydown",e=>e.stopPropagation());
el("effect").onchange=e=>{stage.dataset.projection=e.target.value;window.invalidate3D()};
for(const key of ["zoom","x","y"])el(key).oninput=()=>{
 const i=seatIndex();cards[i][key]=Number(el(key).value);project(i);
 el("restore").disabled=false;refresh();
};
el("restore").onclick=()=>{
 const i=seatIndex();generation++;
 cards[i].source?.close();Object.assign(cards[i],{source:null,x:50,y:20,zoom:100});
 if(!cards[i].image){delete seats[i].portrait;delete seats[i].picture}
 project(i);updateControls();refresh()
};
el("chooseFile").onclick=()=>el("photo").click();
el("photo").onchange=async e=>{
 const file=e.target.files[0];if(!file)return;
 const version=++generation,i=seatIndex(),card=cards[i];
 e.target.value="";
 if(!["image/png","image/jpeg","image/webp"].includes(file.type)||!file.size||file.size>5*1024*1024){
  el("message").textContent="請選 5 MB 以內的 PNG、JPEG 或 WebP";return
 }
 el("message").textContent="正在讀取圖片…";
 try{
  const image=await createImageBitmap(file);
  if(version!==generation){image.close();return}
  card.source?.close();Object.assign(card,{source:image,x:50,y:20,zoom:100});
  project(i);updateControls();refresh()
 }catch{if(version===generation)el("message").textContent="圖片無法讀取，原圖已保留"}
};
