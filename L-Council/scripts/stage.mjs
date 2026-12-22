import * as T from 'three';
import {RoomEnvironment} from 'three/examples/jsm/environments/RoomEnvironment.js';
import {RoundedBoxGeometry} from 'three/examples/jsm/geometries/RoundedBoxGeometry.js';
const pi=Math.PI, tau=pi*2, {sin,cos,pow}=Math;
const V=(...args)=>new T.Vector3(...args), C=s=>new T.Color(s);
const blend=(a,b,t)=>a.clone().lerp(b,t);
const each=(n,fn)=>{for(let i=0;i<n;i++)fn(i,tau*i/n)};
let renderer,env,world,failed,dirty=true,previous=0,t=0,drag=null,offset=0,target=0;
let lastAnchor;
let lastKey="",lastTime=0,lastState="";
const canvas=document.createElement("canvas");
canvas.id="game";canvas.setAttribute("aria-hidden","true");
let contextLost=false,restorePending=false;
// Keep the meeting and its input mounted while the GPU is unavailable.
canvas.addEventListener("webglcontextlost",e=>{
 e.preventDefault();contextLost=true;dirty=true;
});
canvas.addEventListener("webglcontextrestored",()=>{
 if(contextLost){contextLost=false;restorePending=true;dirty=true}
});

function setup(stage){
 renderer=new T.WebGLRenderer({canvas,antialias:true,alpha:false,powerPreference:"low-power"});
 renderer.toneMapping=T.ACESFilmicToneMapping;
 renderer.toneMappingExposure=1.01;
 renderer.shadowMap.enabled=true;renderer.shadowMap.type=T.PCFShadowMap;
 const pmrem=new T.PMREMGenerator(renderer), studio=new RoomEnvironment();
 env=pmrem.fromScene(studio,.045);
 studio.dispose();pmrem.dispose();
 stage.prepend(canvas);
 canvas.onpointerdown=e=>{canvas.setPointerCapture(e.pointerId);drag=e.clientX};
 canvas.onpointermove=e=>{if(drag!==null){target=T.MathUtils.clamp((e.clientX-drag)*.001,-.18,.18);dirty=true}};
 canvas.onlostpointercapture=()=>{drag=null;target=0;dirty=true};
}
function createWorld(version){
 let seed=15249;
 const random=()=>((seed=(1664525*seed+1013904223)>>>0)/4294967296);
 const style=getComputedStyle(document.documentElement), color=k=>C(style.getPropertyValue("--"+k).trim());
 const light=document.documentElement.dataset.mode==="light", city=version===3, library=version===2;
 const [a,b,c]=["accent","accent-2","accent-3"].map(color);
 const accents=[a,b,c];
 const black=C(0x030610),white=C(0xffffff);
 const navy=blend(black,light?color("paper-ink"):color("panel"),.22);
 const main=blend(navy,b,library?.06:.028);
 const alloy=blend(main,white,light?.23:.105);
 const trim=library?blend(c,C(0xc99855),.78):blend(alloy,b,.18);
 const scene=new T.Scene(), camera=new T.PerspectiveCamera(36,1,.1,175);
 scene.environment=env.texture;scene.environmentIntensity=light?.65:library?.38:.235;
 scene.background=navy;scene.fog=new T.FogExp2(blend(navy,library?trim:b,library?.09:.054),city?.032:library?.023:.014);
 const metal=(color,m=.68,r=.29)=>new T.MeshStandardMaterial({color,metalness:m,roughness:r});
 const lit=(color,n=1)=>new T.MeshBasicMaterial({color:color.clone().multiplyScalar(n),toneMapped:false});
 const carbon=metal(blend(navy,white,.024)), iron=metal(alloy),edge=metal(trim,.86,.2);
 const pale=metal(blend(white,b,.105),.63,.26),rubber=metal(0x060a13,.18,.62);
 const warm=lit(trim,2.6),neon=accents.map(x=>lit(x,2.0)),thin=accents.map(x=>lit(x,.52));
 const [green,blue,violet]=neon;
 const sceneNode=(p,x=0,y=0,z=0)=>{const g=new T.Group();g.position.set(x,y,z);p.add(g);return g};
 const geoCache=new Map();
 const geom=(key,init)=>{if(!geoCache.has(key))geoCache.set(key,init());return geoCache.get(key)};
 function obj(p,geo,mat,x=0,y=0,z=0){
  const m=new T.Mesh(geo,mat);p.add(m);m.position.set(x,y,z);
  m.receiveShadow=m.castShadow=!!mat.isMeshStandardMaterial;return m
 }
 function box(p,m,x,y,z,w,h,d,round=0){
  const geo=round?geom([w,h,d,round].join(","),()=>new RoundedBoxGeometry(w,h,d,2,round)):geom("cube",()=>new T.BoxGeometry());
  const mesh=obj(p,geo,m,x,y,z);if(!round)mesh.scale.set(w,h,d);return mesh
 }
 function cyl(p,m,y,r,h,bottom=r,n=80){
  return obj(p,geom("c"+[r,h,bottom,n],()=>new T.CylinderGeometry(r,bottom,h,n)),m,0,y)
 }
 function ball(p,m,x,y,z,rx,ry=rx,rz=rx){
  const mesh=obj(p,geom("ball",()=>new T.SphereGeometry(1,36,24)),m,x,y,z);mesh.scale.set(rx,ry,rz);return mesh
 }
 function hoop(p,m,y,r,d=.02,angle=tau){
  const g=geom("h"+[r,d,angle],()=>new T.TorusGeometry(r,d,6,Math.max(24,Math.floor(152*angle/tau)),angle));
  const mesh=obj(p,g,m,0,y);mesh.rotation.x=pi/2;return mesh
 }
 function radial(p,r,y,angle){const root=sceneNode(p,sin(angle)*r,y,-cos(angle)*r);root.rotation.y=-angle;return root}
 function line(p,verts,tint,opacity=.55){
  const m=new T.LineSegments(new T.BufferGeometry().setFromPoints(verts),new T.LineBasicMaterial({color:tint,transparent:true,opacity,depthWrite:false}));
  p.add(m);return m
 }
 function texture(w,h,paint){
  const cv=document.createElement("canvas");cv.width=w;cv.height=h;paint(cv.getContext("2d"),w,h);
  const tex=new T.CanvasTexture(cv);tex.colorSpace=T.SRGBColorSpace;tex.anisotropy=4;return tex
 }
 const soft=texture(128,128,(ctx)=>{
  const g=ctx.createRadialGradient(64,64,0,64,64,64);
  [1,.73,.3,.13,.04,0].forEach((a,i)=>g.addColorStop([0,.1,.28,.48,.74,1][i],"rgba(255,255,255,"+a+")"));ctx.fillStyle=g;ctx.fillRect(0,0,128,128)
 });
 function glow(p,x,y,z,size,tint,opacity=.7){
  const sp=new T.Sprite(new T.SpriteMaterial({map:soft,color:tint,transparent:true,opacity,depthWrite:false,blending:T.AdditiveBlending,toneMapped:false}));
  sp.position.set(x,y,z);sp.scale.setScalar(size);p.add(sp);return sp
 }
 // Batch repeated rigid details, including the window lights and the scale markings.
 function batch(p){
  const map=new Map();p.updateWorldMatrix(true,true);
  const inverse=p.matrixWorld.clone().invert();
  p.traverse(o=>{if(o.isMesh&&!o.isInstancedMesh&&o.children.length===0&&!o.material.transparent){
   const key=o.geometry.uuid+o.material.uuid;if(!map.has(key))map.set(key,[]);map.get(key).push(o)
  }});
  for(const list of map.values()){
   if(list.length<3)continue;
   const first=list[0],mesh=new T.InstancedMesh(first.geometry,first.material,list.length);
   mesh.castShadow=first.castShadow;mesh.receiveShadow=first.receiveShadow;
   list.forEach((o,i)=>{mesh.setMatrixAt(i,new T.Matrix4().multiplyMatrices(inverse,o.matrixWorld));o.removeFromParent()});
   p.add(mesh)
  }
 }
 const solid=sceneNode(scene),horizon=sceneNode(scene);
 scene.add(new T.HemisphereLight(blend(white,b,.4),a,.65));
 const sun=new T.DirectionalLight(library?0xffe1b8:0xd5f1ff,2.25);
 sun.position.set(-5,12,5);sun.castShadow=true;
 Object.assign(sun.shadow.camera,{left:-10,right:10,top:10,bottom:-10,near:.5,far:36});
 sun.shadow.mapSize.set(1024,1024);sun.shadow.normalBias=.018;sun.shadow.bias=-.0003;
 scene.add(sun);
 const lamp=(p,col,n,x,y,z,d=15)=>{const l=new T.PointLight(col,n,d,2);l.position.set(x,y,z);p.add(l);return l};
 lamp(scene,b,135,0,4,-10,24);lamp(scene,library?trim:c,108,7,5,-2,22);
 lamp(scene,a,60,-7,3,1);lamp(scene,b,12,0,1,0);
 const focused=lamp(scene,a,12,0,0,0,6);
 // The common table has a stepped rim, engraved radials, inlaid arcs and a central projector.
 const table=sceneNode(solid);
 cyl(table,carbon,-.68,7.06,.91,6.46,128);cyl(table,iron,-.31,7.11,.18,7.09,128);
 cyl(table,edge,-.174,7.06,.14,7.14,128);cyl(table,carbon,-.06,6.98,.12,7.06,128);
 hoop(table,blue,-.18,7.1,.034);hoop(table,thin[1],-.54,6.94,.028);
 const topMat=metal(blend(main,black,.73),.34,.39);
 cyl(table,topMat,0,5.45,.048,5.48,144);
 each(96,(i,f)=>{
  const part=radial(table,6.8,0,f);
  box(part,i%8===0?blue:iron,0,.008,0,.05,.034,i%8===0?.3:.125);
  const bar=radial(table,5.1,.039,f);
  box(bar,i%12===0?green:thin[1],0,0,0,.017,.009,i%4?.08:.29);
  if(!(i%4))box(bar,iron,0,0,1.86,.012,.01,3.18);
 });
 [1.3,1.64,2.26,3.63,4.95,5.47,6.56,6.94].forEach((r,i)=>hoop(table,i%3?edge:thin[1],.039,r,.012));
 each(12,(i,t)=>{const seg=sceneNode(table);seg.rotation.y=t;hoop(seg,i%3?thin[1]:blue,.052,5.38,.023,.47);hoop(seg,edge,.058,3.75,.054,.46)});

 const port=sceneNode(table,0,0,1.02);
 cyl(port,iron,.12,1.38,.17,1.55);cyl(port,carbon,.24,1.1,.1,1.32);hoop(port,blue,.26,1.13,.022);
 cyl(port,thin[1],.27,.88,.07);hoop(port,green,.314,.78,.017);
 glow(scene,0,.44,1.02,2.6,b,.24);
 const holo=sceneNode(scene,0,1.07,1.02);
 holo.scale.setScalar(.72);
 each(180,(i,f)=>{
  box(radial(table,3.12,.04,f),i%5===0?thin[1]:iron,0,0,0,.018,.014,i%5===0?.14:.04);
 });
 each(18,(i,f)=>{
  const part=radial(table,4.31,.045,f);
  box(part,carbon,0,0,0,.89,.021,.3);
  box(part,thin[1],0,.015,-.12,.79,.01,.009);
  for(let k=0;k<6;k++)box(part,k<=i%5?neon[i%3]:iron,-.32+k*.082,.019,.014,.04,.012,.08);
  box(part,edge,.263,.025,.008,.204,.02,.12);
 });
 const inset=new T.MeshStandardMaterial({color:blend(black,b,.025),roughness:.28,metalness:.58});
 each(36,(i,f)=>{
  const plate=new T.RingGeometry(1.68,2.96,18,1,f,.168);
  const m=obj(table,plate,i%3===0?inset:carbon,0,.047);m.rotation.x=-pi/2;
 });
 hoop(table,thin[1],.061,2.985,.012);
 // Contact shadows under stands.
 const shadow=new T.MeshBasicMaterial({color:0x000000,map:soft,transparent:true,opacity:.92,depthWrite:false});
 const padShadow=(p,w,y)=>{const m=obj(p,geom("shade"+w,()=>new T.PlaneGeometry(w,w)),shadow,0,y);m.rotation.x=-pi/2};
 padShadow(table,6,.07);
 const wire=(g,tint,opacity=.6)=>{const m=new T.LineSegments(new T.WireframeGeometry(g),new T.LineBasicMaterial({color:tint,transparent:true,opacity,blending:T.AdditiveBlending,depthWrite:false}));holo.add(m);g.dispose();return m};
 if(!city&&!library){
   wire(new T.IcosahedronGeometry(.57,1),b,.58);wire(new T.IcosahedronGeometry(.33,0),a,.91);
   for(let i=0;i<3;i++){const ring=hoop(holo,neon[i],0,.78+.11*i,.009);ring.rotation.set(.9+i*.2,.22,i*1.4)}
   glow(holo,0,0,0,1.08,a,.26);
 }else if(library){
   for(const side of [-1,1]){
    const wing=sceneNode(holo);wing.rotation.z=side*.35;
    for(let i=0;i<5;i++)box(wing,i===0?warm:edge,.49*side,-i*.038,0,.96,.029,1.15);
    each(12,i=>box(wing,thin[2],side*.5,.028,-.46+i*.08,.66-(i%3)*.08,.007,.013))
   }
 }else{
  each(55,i=>{const x=i%11-5,z=Math.floor(i/11)-2,h=(.2+random())*(1-Math.abs(x)*.1);
   box(holo,thin[i%3],x*.16,h*.5-.7,z*.2,.125,h,.15);
   box(holo,neon[i%3],x*.16,h-.7,z*.2,.125,.013,.15)
  });batch(holo)
 }
 const wash=new T.MeshBasicMaterial({color:b,transparent:true,opacity:.044,blending:T.AdditiveBlending,depthWrite:false,side:T.DoubleSide});
 cyl(solid,wash,1,.45,1.44,.91).position.z=1.02;
 // A single inset runs from the active stand to the projector. Its two
 // chevrons indicate the floor, not voice volume or a microphone signal.
 const signal=new T.ShaderMaterial({
  transparent:true,depthWrite:false,
  uniforms:{tint:{value:a},clock:{value:0}},
  vertexShader:`varying vec2 st;
   void main(){st=uv;gl_Position=projectionMatrix*modelViewMatrix*vec4(position,1.);}`,
  fragmentShader:`varying vec2 st;
   uniform vec3 tint;
   uniform float clock;
   void main(){
    float x=abs(st.x-.5)*2.;
    float y=st.y;
    float endcap=smoothstep(0.,.07,y)*smoothstep(0.,.07,1.-y);
    float rail=1.-smoothstep(.015,.05,abs(x-.59));
    float ray=exp(-4.5*x*x);
    float wave=fract(2.*y-.13*x+clock);
    float pulse=smoothstep(.67,.98,wave)*(1.-smoothstep(.98,1.,wave));
    float k=endcap*(ray*(.20+.41*pulse)+.6*rail+.55*pulse*(1.-smoothstep(.40,.59,x)));
    gl_FragColor=vec4(mix(tint,vec3(1.),pulse*.53),clamp(k,0.,1.));
    #include <colorspace_fragment>
   }`
 });
 const link=sceneNode(scene,0,.135,1.02);
 const strip=obj(link,new T.PlaneGeometry(.66,1),signal);
 strip.rotation.x=-pi/2;
 // The seat owns the image. The device beneath it only projects light.
 const figures=[];
 // Two tapered brackets distinguish the speaker even on monochrome themes.
 // One shared geometry, only drawn for the seat with the floor.
 const ticks=[];
 for(const side of [-1,1]) for(let j=-14;j<=14;j++){
   const t=j*pi/54, extent=j===0?.205:j%7===0?.128:.055;
   for(const r of [1.065,1.065+extent])ticks.push(V(side*r*cos(t),r*sin(t),.035));
 }
 const focusScale=line(scene,ticks,a,.94);
 function makeActor(i){
  const p=sceneNode(scene),base=sceneNode(p),head=sceneNode(p,0,1.59,0);
  const tone=[c,b,a,b,c,a,b][i%7],lampMat=lit(tone,1.9);
  cyl(base,carbon,.052,.83,.11,.9,48);cyl(base,iron,.16,.69,.12,.83,48);
  padShadow(p,3.5,.09);const border=hoop(base,lampMat,.162,.775,.036);
  hoop(base,edge,.23,.64,.04);cyl(base,rubber,.255,.57,.06);
  const pool=glow(p,0,.34,0,2.65,tone,.58);
  each(16,(j,f)=>{box(radial(base,.82,.126,f),j%4?carbon:lampMat,0,0,0,.08,.07,.075)});
  hoop(base,lampMat,.288,.46,.016);cyl(base,iron,.29,.38,.06,.42);
  cyl(base,lampMat,.324,.22,.017);hoop(base,pale,.32,.26,.024);
  const rays=[];
  each(32,(j,f)=>{
   const d=.62+.24*cos(j*8);
   rays.push(V(.15*sin(f),.33,.15*cos(f)),V(d*sin(f),.97+.19*sin(5*f),d*.52*cos(f)))
  });
  line(base,rays,tone,.23);batch(base);
  const beam=new T.ShaderMaterial({
   uniforms:{tint:{value:tone}},transparent:true,depthWrite:false,blending:T.AdditiveBlending,
   vertexShader:"varying float h;void main(){h=uv.y;gl_Position=projectionMatrix*modelViewMatrix*vec4(position,1.);}",
   fragmentShader:"uniform vec3 tint; varying float h; void main(){gl_FragColor=vec4(sqrt(tint),.68*pow(1.-h,2.));}"
  });
  obj(p,geom("beam",()=>new T.CylinderGeometry(.96,.19,1.22,48,1,true)),beam,0,.94).scale.z=.63;
  const halo=hoop(head,lampMat,0,1.01,.012,pi*.74);halo.rotation.set(0,0,.13*pi);
  const arc=hoop(head,lampMat,0,1.01,.012,pi*.74);arc.rotation.set(0,0,1.13*pi);
  const flare=glow(p,0,.35,.18,1.64,tone,.74);
  const screen=new T.ShaderMaterial({
   uniforms:{pic:{value:null},tint:{value:tone},mode:{value:0},power:{value:1},clock:{value:0}},
   transparent:true,depthWrite:false,
   vertexShader:"varying vec2 st; void main(){st=uv;gl_Position=projectionMatrix*modelViewMatrix*vec4(position,1.);}",
   fragmentShader:`
    uniform sampler2D pic;
    uniform vec3 tint;
    uniform float mode,power,clock;
    varying vec2 st;
    void main(){
     vec4 src=texture2D(pic,st);
     float iris=1.-abs(mode-1.);
     float holo=1.-step(.5,mode);
     vec2 q=abs(st-.5);
     float r=mix(length(q*vec2(1.94,1.58)),length(q)*2.,iris);
     float fade=1.-smoothstep(mix(.75,.975,iris),1.,r);
     float vignette=smoothstep(0.,mix(.20,.01,iris),st.y);
     float coverage=src.a*fade*vignette;
     vec3 rgb=pow(max(src.rgb,vec3(0.)),vec3(.45));
     vec3 accent=pow(tint,vec3(.45));
     float grey=dot(rgb,vec3(.25,.64,.11));
     float rows=.5+.5*sin(gl_FragCoord.y*1.91+clock*2.);
     vec3 mono=accent*(.13+sqrt(grey)*.91)+vec3(smoothstep(.19,1.,grey)*.61);
     vec3 finalColor=mix(rgb,mono,mix(.02,.78,holo));
     float scan=1.-smoothstep(0.,.055,abs(st.y-fract(clock*.19)));
     finalColor+=accent*(.055+scan*.16*holo+.41*pow(1.-st.y,4.));
     finalColor*=power*(1.-(.035+.115*holo)*rows);
     gl_FragColor=vec4(finalColor,coverage*(.99-.07*holo));
    }`
  });
  const image=obj(head,geom("portrait",()=>new T.PlaneGeometry(1.98,1.98)),screen);
  image.renderOrder=3;
  const tex=new T.CanvasTexture(document.createElement("canvas"));
  tex.colorSpace=T.SRGBColorSpace;
  screen.uniforms.pic.value=tex;
  figures.push({p,head,lampMat,tone,pool,border,halo,arc,flare,screen,tex,image});
 }
 each(8,makeActor);
 // Space, cliffs of books and city blocks use different geometry rather than replacing a backdrop.
 const haze=sceneNode(scene);
 const sky=new T.Mesh(new T.SphereGeometry(121,46,30),new T.ShaderMaterial({
  side:T.BackSide,depthWrite:false,uniforms:{top:{value:navy},horizon:{value:blend(main,library?trim:b,.105)},tint:{value:c}},
  vertexShader:"varying vec3 v; void main(){v=position;gl_Position=projectionMatrix*modelViewMatrix*vec4(position,1.);}",
  fragmentShader:`varying vec3 v; uniform vec3 top,horizon,tint;
   void main(){vec3 d=normalize(v);float l=exp(-abs(d.y+.115)*12.);vec3 col=mix(top,horizon,l)+tint*.025*exp(-abs(d.y-.08)*8.);
   gl_FragColor=vec4(col,1.);
   #include <tonemapping_fragment>
   #include <colorspace_fragment>
   }`}));
 horizon.add(sky);
 const dust=[];
 each(1800,()=>dust.push((random()-.5)*74,(random()-.38)*30,4-random()*69));
 haze.add(new T.Points(new T.BufferGeometry().setAttribute('position',new T.Float32BufferAttribute(dust,3)),new T.PointsMaterial({color:b,size:.064,transparent:true,opacity:.72})));
 let rain;
 if(version===1){
  const stars=[];
  each(5900,()=>stars.push((random()-.5)*135,(random()-.4)*64,-28-random()*49));
  horizon.add(new T.Points(new T.BufferGeometry().setAttribute('position',new T.Float32BufferAttribute(stars,3)),new T.PointsMaterial({color:0xffffff,size:.123,fog:false})));
  const planet=sceneNode(horizon,-25,-3,-44);
  obj(planet,geom("atmo",()=>new T.SphereGeometry(14.2,90,58)),new T.ShaderMaterial({
   uniforms:{day:{value:b},land:{value:c},night:{value:navy}},vertexShader:`varying vec3 norm,pos,eye;
    void main(){norm=normal;pos=position;eye=cameraPosition-(modelMatrix*vec4(position,1.)).xyz;gl_Position=projectionMatrix*modelViewMatrix*vec4(position,1.);}`,
   fragmentShader:`varying vec3 norm,pos,eye;uniform vec3 day,land,night;
   void main(){ vec3 n=normalize(norm);float edge=pow(1.-max(0.,dot(n,normalize(eye))),3.);
   float sun=smoothstep(-.17,.55,dot(n,normalize(vec3(1.,1.,.18))));
   float x=pos.x;float y=pos.y+.32*x+sin(.55*x+.4*pos.z)*.33+.18*sin(2.*x+pos.y);
   float bands=.33+.19*sin(2.1*y)+.13*sin(5.*y+sin(x))+.1*sin(19.*y+.3*cos(5.*x));
   gl_FragColor=vec4(night+sun*mix(land,day,bands)*(.026+.185*bands)+edge*(.33+sun*2.)*day,1.);
   #include <tonemapping_fragment>
   #include <colorspace_fragment>
   }`}));
  const orbit=sceneNode(planet);orbit.rotation.set(.18,.08,-.32);
  each(15,i=>hoop(orbit,i%4?thin[1]:neon[2],0,16+.33*i,i%5?.034:.145));
  glow(horizon,-16,7,-40,19,b,.8);
  // A pair of open luminous hourglass towers reuses the geometry of the original council chamber.
  for(const sign of [-1,1]){
   const tower=sceneNode(horizon,sign*12.2,1.55,-11.5);
   const wires=[];
   each(48,(i,f)=>{
    const r=2.26;
    for(const s of [-1,1])wires.push(V(r*sin(f),-7,r*cos(f)),V(r*sin(f+2.16*s),7,r*cos(f+2.16*s)));
   });
   line(tower,wires,b,.68);
   for(const s of [-1,1]){hoop(tower,blue,7*s,2.26,.048);cyl(tower,iron,7.2*s,2.56,.38)}
   const gem=obj(tower,new T.OctahedronGeometry(1.4),new T.MeshStandardMaterial({color:edge.color,metalness:.55,roughness:.14,emissive:b,emissiveIntensity:.24,flatShading:true}));
   gem.scale.y=1.6;glow(tower,0,0,1.5,5.1,b);
  }
  each(8,i=>{
   const ring=hoop(horizon,i%4===1?blue:iron,0,14+i*.095,i%4===1?.032:.105);
   ring.rotation.x=1.16;ring.position.set(0,.1,-10.3)
  });
 }else if(library){
  const shelves=texture(1024,1024,ctx=>{
    ctx.fillStyle="#170f0d";ctx.fillRect(0,0,1024,1024);
    for(let y=0;y<1024;y+=128){
     for(let x=0;x<1024;){
      const w=8+random()*28,h=56+random()*49;
      ctx.fillStyle=["#5f3427","#735139","#633834","#6a7675","#c9a86c","#5c4948","#413438","#335259"][Math.floor(random()*8)];
      ctx.fillRect(x,y+114-h,w,h);
      ctx.fillStyle="#f9d899";for(const j of [6,13,28,h-6])ctx.fillRect(x+2,y+114-h+j,w-4,2);
      ctx.fillStyle="#1b12144f";ctx.fillRect(x,y+114-h,4,h);
      x+=w+2
     }
     ctx.fillStyle="#d59f4e";ctx.fillRect(0,y+114,1024,4)
    }
  });
  const paper=new T.MeshStandardMaterial({map:shelves,emissiveMap:shelves,emissive:0xffbd8c,emissiveIntensity:.48,roughness:.66});
  const wood=metal(0x482b1b,.14,.46);
  each(23,(j)=>{
   const g=radial(horizon,12.75,-2,(j-11)*.217);
   each(4,k=>{box(g,paper,0,k*3.7,0,2.5,3.7,.24);box(g,wood,0,k*3.7-1.86,.2,2.8,.19,.71)});
   box(g,wood,-1.3,5,.26,.28,16,.76);box(g,warm,-1.36,5,.705,.024,16,.05);
   if(j%2){
    const p=sceneNode(g,-1.32,0,1);
    cyl(p,wood,4,.39,15,.54,12);each(6,k=>hoop(p,edge,-1+k*1.9,.584,.086));
    box(p,warm,0,4,.55,.066,13,.08)
   }
  });
  [1.45,5.22,9.04].forEach(h=>{
   for(const m of [hoop(horizon,wood,h,11.98,.32,pi),hoop(horizon,warm,h-.27,11.79,.054,pi)])m.rotation.x=-pi/2;
   hoop(horizon,edge,h+.98,11.46,.065,pi).rotation.x=-pi/2;
   each(180,(i,t)=>cos(t)>0&&box(radial(horizon,11.46,h+.52,t),edge,0,0,0,.04,.91,.04))
  });
  for(const sign of [-1,1]){
   const fixture=sceneNode(horizon,sign*8.9,4.7,-6.2);
   each(6,i=>{const l=radial(fixture,1.1,i*.52-2,i*2.27);
    cyl(l,edge,3.1,.016,5);cyl(l,warm,.2,.17,1,.17,12);hoop(l,edge,.68,.21,.05);hoop(l,edge,-.27,.21,.05);
    glow(l,0,.1,.22,1.8,trim)});
   lamp(scene,0xffc16b,80,sign*8,5,-6,11);
  }
  each(60,(i,t)=>{if(cos(t)<0)return;const g=radial(horizon,9,0,t);box(g,edge,0,1,.2,.064,13,.1)});
  hoop(horizon,edge,7,9,.3);hoop(horizon,warm,6.8,9,.062)
 }else{
  const blocks=texture(256,512,ctx=>{
   ctx.fillStyle="#101324";ctx.fillRect(0,0,256,512);
   each(24,i=>each(45,j=>{
    const val=random();ctx.fillStyle=val<.23?"#141732":val<.44?"#333548":val<.57?"#556490":val<.77?"#9fb9ff":val<.87?"#f4c18e":"#dffcfa";
    ctx.fillRect(2+i*10.62,4+j*11.2,8,3+random()*4)
   }))
  });
  const mats=[...accents,white].map(col=>new T.MeshStandardMaterial({color:0x090e19,map:blocks,emissiveMap:blocks,emissive:col,emissiveIntensity:.46}));
  each(185,i=>{
   const x=(random()-.5)*87,z=-15-random()*59,h=7+pow(random(),2)*20,w=1.4+random()*4;
   const g=sceneNode(horizon,x,h/2-13,z);g.rotation.y=random()*.6;
   box(g,mats[i%4],0,0,0,w,h,w);
   box(g,carbon,0,h/2+.43,0,w*.72,.87,w*.76);
   box(g,neon[i%3],0,h/2,0,w,.075,w);
   if(i%2){box(g,neon[i%3],w/2,0,w/2,.067,h,.067);box(g,iron,0,h/2+1,0,.06,4,.06);ball(g,violet,0,h/2+3,0,.13)}
  });
  const streaks=[];
  each(2900,()=>{
   const x=random()*53-26.5,y=random()*35-10,z=-9-random()*13;
   streaks.push(V(x,y,z),V(x-.052,y-.47,z))
  });
  rain=line(horizon,streaks,b,.29);
  for(let i=-3;i<=3;i++){
   const r=radial(horizon,9.25,0,.434*i);
   box(r,carbon,0,2,0,.38,22,.64);
   box(r,blue,.18,2,.36,.036,22,.055);
  }
  hoop(horizon,carbon,.58,9.26,.158);hoop(horizon,blue,.71,9.26,.024);
 }
 batch(solid);batch(horizon);
 const origin=V(),point=V();
 function draw(frame,time,offset){
  const {seatNodes,W,H,tableRot,span,wrapDeg,view}=frame;
  const aspect=W/H, crop=1.7/aspect;
  const wideLayout=frame.stage.dataset.layout==="base";
  const y=wideLayout?2.55:1.96;
  camera.aspect=aspect;camera.fov=2*Math.atan(.322*Math.max(.86,crop))*180/pi;
  const yaw=offset+.04*sin(tableRot*pi/90);
  camera.position.set(13*sin(yaw),5.16,13*cos(yaw));camera.lookAt(0,y,0);camera.updateProjectionMatrix();camera.updateMatrixWorld();
  const speaker=view.seats.findIndex(s=>s.speaking);
  focused.intensity=speaker<0?0:16;
  link.visible=focusScale.visible=false;
  for(const fig of figures)fig.p.visible=false;
  for(const [i,seat] of view.seats.entries()){
   const info=seatNodes.get(seat.id);if(!info||!figures[i])continue;
   const {p,head,pool,flare,lampMat,tone,border,halo,arc,screen,tex,image}=figures[i];
   p.visible=true;
   const deg=info.fixed?((Math.abs(info.baseDeg)===66?59:81)*Math.sign(info.baseDeg)):wrapDeg(info.baseDeg+tableRot,span);
   const angle=deg*pi/180*(info.fixed?1:.87);
   const r=info.fixed?6.02:5.81;
   const is=speaker===i,hot=frame.focusId===seat.id;
   const scale=(info.fixed ? .7 : is ? 1.035 : .92)*(info.fixed?1:Math.max(.08,Math.min(1,(span/2-Math.abs(deg))/8)));
   p.scale.setScalar(scale);
   p.position.set(sin(angle)*r,0,-cos(angle)*r);p.rotation.y=-angle*.64;
   head.lookAt(camera.position);
   const mode=frame.stage.dataset.projection;
   const photo=portrait(info,seat,frame.icons);
   if(photo&&tex.image!==photo){tex.image=photo;tex.needsUpdate=true}
   image.visible=!!photo;
   const u=screen.uniforms;
   u.clock.value=time;
   u.mode.value=mode==="iris"?1:mode==="color"?2:0;
   u.power.value=seat.picture?(is?1.22:hot?1.14:1.035):.92;
   u.tint.value=is?a:tone;
   halo.visible=arc.visible=is||!!seat.hand||hot||mode==="iris";
   halo.material=arc.material=seat.hand?violet:is?green:lampMat;
   halo.rotation.z=pi*.13+time*.16;
   arc.rotation.z=halo.rotation.z+pi;
   const beat=is?.76+.21*sin(time*9)*sin(time*13):.35;
   lampMat.color.copy(is?a:tone).multiplyScalar(is?3.2:1.34);
   border.material=halo.material;pool.material.opacity=beat;flare.material.opacity=beat;
   if(is){
    focused.position.copy(p.position).add(V(0,1.5,1.55));
    focusScale.visible=scale>=.45;
    head.getWorldPosition(focusScale.position);
    focusScale.quaternion.copy(camera.quaternion);
    focusScale.scale.setScalar(scale);
    const dx=p.position.x-link.position.x,dz=p.position.z-link.position.z;
    const length=Math.hypot(dx,dz)-1.55-.51*scale;
    link.visible=scale>=.45&&length>0;
    link.rotation.y=Math.atan2(-dx,-dz);
    strip.scale.y=length;strip.position.z=-1.55-length*.5;
    signal.uniforms.clock.value=frame.reducedMotion?.31:time*.72;
   }
   point.set(0,1.32*scale,0).add(p.position).project(camera);
   const x=(point.x+1)*W*.5,y=(1-point.y)*H*.5;
   origin.copy(p.position).project(camera);
   const node=info.el;
   node.style.setProperty("--px",x+"px");node.style.setProperty("--py",y+"px");
   node.style.setProperty("--hit",Math.min(H*.128*scale,info.fixed?W*.069:W*.103)+"px");node.style.setProperty("--drop",Math.max(22,(1-origin.y)*H*.5-y-2)+"px");
   node.style.visibility=scale<.45?"hidden":"visible";
   frame.seatPos.set(seat.id,{x,y,nx:x/W*2-1,speaking:is});
   if(is&&frame.box.offsetWidth)frame.beamPin.style.left=T.MathUtils.clamp(x-frame.box.offsetLeft,26,frame.box.offsetWidth-26)+"px";
  }
  holo.rotation.y=library?.18*sin(time*.6):time*.35;
  holo.position.y=.89+.05*sin(1.2*time);
  if(rain)rain.position.y=-time*4%8;
  haze.rotation.y=time*.008;
  renderer.render(scene,camera);
 }
 function dispose(){
  for(const f of figures)f.tex.dispose();
  const mats=new Set(),geos=new Set();
  scene.traverse(o=>{if(o.isInstancedMesh||o.isLight)o.dispose?.();if(o.geometry)geos.add(o.geometry);if(o.material)mats.add(o.material)});
  for(const m of mats){m.map?.dispose();m.dispose()}for(const g of geos)g.dispose();
 }
 return {draw,dispose}
}
// Use only the avatar the existing seat has already loaded. Cache at most one
// generated glyph per role. A late image load invalidates a reduced-motion frame.
const glyphs = new Map(), photos = new WeakMap();
function portrait(info,seat,icons) {
 const img=info.el.querySelector(".orb img");
 if(img && img.complete && img.naturalWidth){
  if(!photos.get(img)){
   const cv=document.createElement("canvas");cv.width=cv.height=448;
   const n=Math.min(img.naturalWidth,img.naturalHeight);
   cv.getContext("2d").drawImage(img,(img.naturalWidth-n)/2,(img.naturalHeight-n)*.18,n,n,0,0,448,448);
   photos.set(img,cv);
  }
  return photos.get(img);
 }
 if(img && !photos.has(img)){
  img.addEventListener("load",()=>{photos.delete(img);dirty=true},{once:true});
  photos.set(img,null);
 }
 const key=icons[seat.kind]||'seatExpert';
 if(!glyphs.has(key)){
  const cv=document.createElement("canvas");cv.width=cv.height=448;
  const glyph=new Image();
  glyph.onload=()=>{cv.getContext("2d").drawImage(glyph,99,99,250,250);glyphs.set(key,cv);dirty=true};
  glyphs.set(key,null);
  glyph.src="data:image/svg+xml,"+encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="250" height="250" fill="none" stroke="white" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.2">'+ICONS[key]+'</svg>');
 }
 return glyphs.get(key);
}
window.LCStage=frame=>{
 const {stage,W,H,now,view}=frame;
 const v=Number(stage.dataset.place||1);
 const anchor=frame.seatNodes.values().next().value?.el;
 if(anchor!==lastAnchor){dirty=true;lastAnchor=anchor}
 function reset(){
  if(stage.classList.contains("playing")){
   stage.classList.remove("playing");
   for(const info of frame.seatNodes.values()){info.el.style.left=info.x+"px";info.el.style.top=info.y+"px";info.el.style.visibility=""}
   if(world){world.dispose();world=null}lastKey="";lastAnchor=null;lastState="";
  }
  if(failed||contextLost)stage.dataset.fallback="true";
  else delete stage.dataset.fallback;
  return false
 }
 if(!v||W<900||H<580||failed||contextLost||!view.seats.length||view.seats.length>8)return reset();
 // Stabilize the wrapping arc immediately in the low-motion preview.
 if(frame.reducedMotion){
  const who=frame.seatNodes.get(view.seats.find(s=>s.speaking)?.id);
  frame.tableRot=who&&!who.fixed?-who.baseDeg:0;
 }
 try{
  if(restorePending){
   // Three has restored the context. Rebuild the generated lighting and scene once.
   restorePending=false;
   reset();
   env?.dispose();renderer?.dispose();env=renderer=null;
   previous=lastTime=offset=target=0;drag=null;dirty=true;
  }
  if(!renderer)setup(stage);
  else if(!canvas.isConnected)stage.prepend(canvas);
  stage.classList.add("playing");
  const key=v+"-"+document.documentElement.dataset.theme+"-"+document.documentElement.dataset.mode;
  // With motion disabled, table rotation alone misses a switch between
  // fixed seats and changes to a raised hand. Redraw once on those changes.
  const seats=frame.reducedMotion?view.seats.map(s=>[s.id,!!s.speaking,!!s.hand,!!s.picture].join(",")).join(";"):"";
  const stamp=[key,W,H,frame.focusId,frame.tableRot.toFixed(2),frame.reducedMotion,seats,stage.dataset.projection].join(":");
  if(key!==lastKey){world?.dispose();world=createWorld(v);lastKey=key;dirty=true}
  if(!dirty&&(now-lastTime<33||(frame.reducedMotion&&stamp===lastState)))return true;
  if(!lastState||W!==previous||canvas.dataset.h!==String(H)){
   renderer.setPixelRatio(Math.min(1.65,devicePixelRatio,1850/W));renderer.setSize(W,H,false);previous=W;canvas.dataset.h=H
  }
  if(!frame.reducedMotion)t+=Math.min(.1,(now-lastTime)/1000);
  offset=frame.reducedMotion?target:offset+.16*(target-offset);
  world.draw(frame,t,offset);dirty=Math.abs(offset-target)>.001;
  lastTime=now;lastState=stamp;
  return true
 }catch(e){failed=true;console.error(e);return reset()}
};
