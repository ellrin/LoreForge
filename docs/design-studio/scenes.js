"use strict";
// Three spaces, same four selectable items in each view. Geometry inherits LoreTheme.
const focusIndex={B:0,C:0,S:0};
const spaces={
 B:["知識卡",["概念","圖表","寫作","資料"],["32","20","18","9"],["實驗設計、統計與驗證","流程圖、圖說與比較","段落、轉折與慣用語","測試記錄與來源"]],
 C:["開會",["討論","研究發想","專案","改論文"],["01","02","03","04"],["主持、提問、整理、紀錄","文獻、假說、方法、驗證","目標、實作、測試、進度","審稿、統計、敘事、圖表"]],
 S:["相鄰檔案",["論文草稿","實驗記錄","比較圖","修訂稿"],["TEX","CSV","SVG","DOCX"],["第 3 章 · 結果","兩組資料 · 同一負載","圖 2 · 延遲比較","審閱 · 第 2 版"]]
};
const a1="var(--accent-text)",a2="var(--accent-2-text)",a3="var(--accent-3-text)",ink="var(--text)",bg="var(--panel)";
const tau=2*Math.PI, {cos,sin}=Math;
function loop(n,cb){return Array.from({length:n},(_,i)=>cb(i,i/n)).join("")}
const pt=(x,y)=>[+x.toFixed(2),+y.toFixed(2)];
const polar=(r,t,h=1)=>pt(r*cos(t),r*sin(t)*h);
const col=i=>[a1,a2,a3,ink][i%4];
const line=(p,q,c=a2,o=.5,w=1)=>`<path d="M${p}L${q}" stroke="${c}" stroke-width="${w}" opacity="${o}"/>`;
const dot=(p,r,c=a1,o=1)=>`<circle cx="${p[0]}" cy="${p[1]}" r="${r}" fill="${c}" opacity="${o}"/>`;
const ring=(r,c=a1,o=.4,ry=r,dash="none",w=1)=>`<ellipse rx="${r}" ry="${ry}" stroke="${c}" stroke-dasharray="${dash}" opacity="${o}" stroke-width="${w}"/>`;
const txt=(p,s,c=ink,size=12)=>`<text x="${p[0]}" y="${p[1]}" fill="${c}" text-anchor="middle" font-size="${size}">${s}</text>`;
const group=(p,body,cls="")=>`<g transform="translate(${p})"><g class="${cls}">${body}</g></g>`;
const ticks=(r,h=1,n=120)=>loop(n,(i,t)=>line(polar(r,t*tau,h),polar(r+(i%10?i%5?4:8:15),t*tau,h),i%10?a2:a1,i%5?.26:.85,i%5?1:2));
const glow=(p,c=a1,r=4)=>dot(p,r*4,c,.06)+dot(p,r*2,c,.18)+dot(p,r,c)+dot(p,r*.45,bg);
const disc=(p,i,label,n)=>group(p,`<g data-do="focus${i}" class="target">${dot([0,0],i===n?35:30,bg)}${ring(i===n?35:30,col(i),1,undefined,"none",i===n?2:1)}${txt([0,5],label,col(i),14)}</g>`);
function brain(v,n){
 const counts=[32,20,18,9];
 if(v===0){
  let base=ticks(216)+ring(208,a2,.35)+ring(174,a1,.4,174,"2 8")+ring(155,a3,.18);
  let start=-Math.PI/2;
  counts.forEach((count,i)=>{
   const size=count/79*tau;
   base+=`<g transform="rotate(${start*360/tau})" class="target" data-do="focus${i}">${ring(193,col(i),i===n?1:.46,193,`${size*193-6} 1300`,i===n?15:7)}</g>`;
   base+=group(polar(251,start+size/2,.91),txt([0,5],spaces.B[1][i]+" "+count,col(i),14));
   start+=size;
  });
  // Split, folded cerebral surface projected into the two lobes.
  const surface=(side,u,t)=>{
   const f=(1+.09*cos(8*t+4*sin(3*u))+.045*sin(17*t+9*u))*sin(u);
   return pt(side*(9+56*f*(1+cos(t))),-127*cos(u)+14*sin(t)*sin(u)+6*cos(8*u+3*t));
  };
  let mesh="";
  for(const side of [-1,1]){
   mesh+=loop(42,(i,t)=>`<polyline points="${loop(80,j=>surface(side,Math.PI*j/79,t*tau)+" ")}" stroke="url(#wire)" stroke-width="1.2" opacity="${.22+.45*Math.abs(cos(t*tau))}"/>`);
   mesh+=loop(36,(i,u)=>`<polyline points="${loop(48,j=>surface(side,Math.PI*u,j/47*tau)+" ")}" stroke="${col(n)}" opacity=".24"/>`);
   mesh+=loop(12,i=>glow(surface(side,.45+(i*1.41)%2.3,i*4+n),col(n),2.5));
  }
  return base+group([0,0],mesh,"drift")+group([0,0],ring(164,col(n),.8,164,"64 105 8 270",2),"spin");
 }
 if(v===1){
  let centers=[[-145,-92],[125,-90],[147,103],[-115,110]],g="";
  centers.forEach((p,i)=>{
   const pts=Array.from({length:counts[i]},(_,j)=>polar(13*Math.sqrt(j+1)+28,j*2.4,.88));
   g+=`<path d="M0 0 Q${p[0]},0 ${p}" stroke="${col(i)}" stroke-dasharray="4 5" class="march"/>`;
   g+=group(p,`<g class="target" data-do="focus${i}" opacity="${i===n?1:.52}">${loop(pts.length,j=>line(pts[j],pts[(j+5)%pts.length],col(i),.35)+line(pts[j],[0,0],col(i),.36))}${loop(pts.length,j=>glow(pts[j],col(i),j%6?2.6:4))}${disc([0,0],i,spaces.B[1][i],n)}</g>`);
  });
  return g+glow([0,0],a1,7);
 }
 const peaks=[[-.69,0],[-.24,.35],[.24,-.35],[.69,.12]];
 const pos=(x,z)=>pt(275*x+36*z,108+98*z-185*peaks.reduce((s,[u,w],i)=>s+Math.exp(-24*(x-u)**2-4*(z-w)**2)*Math.sqrt(counts[i]/32),0));
 return loop(57,(j,t)=>`<polyline fill="${bg}" points="${loop(110,i=>pos(2*i/109-1,2*t-1)+" ")}" stroke="url(#wire)" opacity=".84"/>`)+
 loop(4,i=>{const p=pos(...peaks[i]);return line(p,[p[0],p[1]-60],col(i),1)+glow(p,col(i),n===i?7:3)+group([p[0],p[1]-75],txt([0,0],spaces.B[1][i]+" "+counts[i],col(i),15))});
}
function council(v,n){
 const names=spaces.C[3][n].split("、");
 if(v===1)return loop(4,i=>group([0,(i-1.5)*100],txt([-263,5],names[i],col(i),15)+line([-212,0],[296,0],col(i),.3)+
 loop(108,(j,t)=>{const x=j*4.65-208,r=2+39*Math.exp(-((t-.18-i*.19)**2)*32)*(.51+.49*cos(j*j+i+n));return line([x,-r],[x,r],col(i),.85,2.6)})+
 group([-126+i*95,0],ring(46,col(i),.45,46,"3 6"),"spin")));
 if(v===2)return loop(4,i=>{
  const x=(i%2?1:-1)*131,y=(i<2?-1:1)*91;
  return line([x,y],[0,0])+group([x,y],`<path d="M-110 -69H85L110 -44V69H-85L-110 44Z" fill="${bg}" stroke="${col(i)}"/>`+
    group([-46,0],loop(9,j=>`<g transform="rotate(${j*(i+2)})"><rect x="-26" y="-26" width="52" height="52" stroke="${col(i)}" opacity=".56"/></g>`),"spin")+
    txt([42,-9],"0"+(i+1),col(i))+txt([42,18],names[i],ink,17))
 })+glow([0,0],a1,6);
 let grid=loop(6,i=>group([0,55+i*6],ring(242,a2,.28,122)))+group([0,50],ring(244,a2,.9,122)+ticks(252,.5)+ring(162,a3,.6,81,"7 4")+ring(112,a1,.4,56));
 grid+=loop(4,i=>{
   const p=polar(201,i*tau/4,.49);p[1]+=49;
   return line(p,[0,50],col(i),.7)+group(p,ring(53,col(i),.85,25)+ring(45,col(i),.8,21,"4 3")+
    loop(10,j=>line(polar(36,j*tau/10,.4),[0,-73],col(i),.14))+
    group([0,-42],dot([0,0],25,bg)+loop(5,j=>ring(25,col(i),.88,5+j*5))+ring(12,col(i),.78,25),"drift")+
    txt([0,45],names[i],col(i),16));
 });
 return grid+group([0,50],loop(5,i=>ring(65-8*i,a2,.5,32-4*i))+glow([0,0],a1,6));
}
function shelf(v,n){
 const docs=spaces.S[2];
 if(v===1){
   const pts=[[-216,-102],[-66,28],[84,28],[212,142]];
   return loop(6,i=>`<path d="M-315 ${i*11-116} H-216 L-66 ${i*11+14}H84L212 ${i*11+128}H310" stroke="${col(i)}" stroke-width="3" opacity="${i===n?1:.24}"/>`)+
   loop(4,i=>{const [x,y]=pts[i];return line([x,y],[x,y-80],col(i),1)+group([x,y-91],txt([0,0],spaces.S[1][i],col(i),14))+disc([x,y],i,docs[i],n)});
 }
 if(v===2)return loop(4,j=>{
  const i=(j+n+1)%4, x=-66+38*j,y=185-j*83;
  return group([x,y],loop(4,l=>`<path transform="translate(0 ${l*-5})" d="M-169 0L-15 -83L166 -4L12 79Z" stroke="${col(i)}" fill="${bg}"/>`)+
    `<path d="M-169 -15L-15 -98L166 -19L12 64Z" fill="${col(i)}" opacity=".12"/>`+
    loop(5,l=>line([-114+l*13,-20+l*6],[-29+l*13,-65+l*6],col(i),.6,3))+txt([52,-9],docs[i],col(i),16)+
    line([-169,-16],[-201,-16],col(i),.8)+txt([-229,-12],"0"+(i+1),col(i)));
 });
 let g=ticks(218)+ring(208,a2,.4)+ring(121,a1,.55,121,"5 6")+
 loop(7,j=>`<g transform="rotate(${j*26})">${ring(202,a2,.23,66+j*5)}</g>`);
 g+=loop(44,(j,t)=>dot(polar(145+44*sin(j*2.1),tau*t),j%5?1.6:3,col(j),.6));
 return g+loop(4,i=>{
   const p=i===n?[0,0]:polar(162,((i-n+4)%4-1)*tau/3-tau/4);
   return line(p,[0,0],col(i),.72,1.5)+disc(p,i,docs[i],n)+group([p[0],p[1]+55],txt([0,0],spaces.S[1][i],ink,14));
 });
}
function scene(k,v){
 const n=focusIndex[k], [heading,names,values,details]=spaces[k];
 const art=({B:brain,C:council,S:shelf})[k](v,n);
 return `<div class="scene"><div class="space">
 <svg role="img" aria-label="${groups[k][3][v]} · ${names[n]}" viewBox="-340 -258 680 516" fill="none">
 <defs><linearGradient id="wire" x2="80%" y2="100%"><stop stop-color="${a1}"/><stop offset=".48" stop-color="${a2}"/><stop offset="1" stop-color="${a3}"/></linearGradient></defs>
 ${loop(140,j=>dot([sin(j*36)*322,cos(j*25)*246],j%10?.8:1.7,col(j),.22))}
 ${art}</svg></div>
 <aside><small>L / ${groups[k][0].toUpperCase()}</small><h2>${heading}${k==="B"?"　79":""}</h2>
 ${names.map((name,i)=>tag(`<i style="--c:${col(i)}"></i>${name}<span class="grow"></span><em>${values[i]}</em>`,"focus"+i,"row",pressed(n===i))).join("")}
 <p aria-live="polite">${details[n]}</p></aside></div>`;
}
