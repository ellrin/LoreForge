import * as T from 'three'

/** Low-poly field uniform with separate joints for the walking cycle. Forward is +Z. */
export function makeWalker(companion=false) {
 const body=new T.Group()
 const materials:T.Material[]=[], geometries:T.BufferGeometry[]=[]
 const color=(c:number)=>{
  const mat=new T.MeshStandardMaterial({color:c,flatShading:true,roughness:.72,metalness:.07})
  materials.push(mat);return mat
 }
 const charcoal=color(0x232631),fabric=color(0x333844),boots=color(0x171c29),skin=color(0xc88e72)
 const trim=color(companion?0x89e4ea:0xeec032),hair=color(companion?0xbce4ef:0x181f2a)
 const white=color(0xd9e6ea), visor=color(0x344655)
 const ellipsoid=new T.SphereGeometry(1,10,8);geometries.push(ellipsoid)
 function ell(parent:T.Object3D,x:number,y:number,z:number,w:number,h:number,d:number,mat:T.Material) {
  const p=new T.Mesh(ellipsoid,mat);p.position.set(x,y,z);p.scale.set(w,h,d);parent.add(p);return p
 }
 function form(parent:T.Object3D,x:number,y:number,z:number,profile:[number,number][],depth:number,mat:T.Material){
  const geo=new T.LatheGeometry(profile.map(([r,y])=>new T.Vector2(r,y)),10)
  geometries.push(geo)
  const part=new T.Mesh(geo,mat);part.position.set(x,y,z);part.scale.z=depth;parent.add(part);return part
 }
 function joint(x:number,y:number,z:number) {
  const g=new T.Group();g.position.set(x,y,z);body.add(g);return g
 }
 const legs:T.Group[]=[],arms:T.Group[]=[]
 for(const side of [-1,1]){
  const leg=joint(side*.137,.98,0);legs.push(leg)
  form(leg,0,0,0,[[.055,-.83],[.10,-.77],[.09,-.64],[.115,-.48],[.103,-.43],[.147,-.18],[.146,-.025],[.08,.02]],.91,fabric)
  form(leg,0,-.63,0,[[.10,-.23],[.11,-.15],[.10,.025]],1.04,boots)
  ell(leg,0,-.878,.066,.115,.094,.185,boots)
  ell(leg,side*.09,-.28,-.015,.07,.125,.108,charcoal)
 }
 form(body,0,0,0,[[.16,.9],[.24,.99],[.25,1.11],[.21,1.29],[.13,1.39]],.72,charcoal)
 form(body,0,0,0,[[.20,1.08],[.255,1.11],[.27,1.21],[.27,1.34],[.293,1.53],[.278,1.63],[.16,1.69]],.69,fabric)
 form(body,0,0,0,[[.255,1.53],[.292,1.55],[.284,1.62],[.15,1.695]],.73,companion?charcoal:trim)
 form(body,0,0,0,[[.143,1.63],[.155,1.72],[.14,1.75]],1,boots)
 ell(body,0,1.43,-.185,.161,.026,.014,companion?white:trim)
 ell(body,0,1.40,-.184,.104,.017,.012,white)
 for(const side of [-1,1]){
  const arm=joint(side*.264,1.58,0);arm.rotation.z=side*.10;arms.push(arm)
  form(arm,0,0,0,[[.052,-.56],[.073,-.51],[.083,-.35],[.102,-.3],[.088,-.25],[.129,-.12],[.12,-.04],[.065,.022]],1.06,fabric)
  ell(arm,side*.013,-.09,0,.133,.139,.135,companion?charcoal:trim)
  ell(arm,0,-.535,0,.068,.10,.07,boots)
  ell(arm,side*.083,-.32,.004,.016,.065,.066,companion?trim:white)
 }
 ell(body,0,1.797,0,.144,.184,.145,skin)
 ell(body,0,1.90,-.014,.162,.146,.152,hair)
 ell(body,0,1.806,-.075,.158,companion?.18:.118,.102,hair)
 for(const side of [-1,1]){
  ell(body,side*.131,1.81,.004,.057,companion?.14:.091,.098,hair)
  if(companion){ell(body,side*.166,1.83,-.003,.043,.076,.068,visor);ell(body,side*.188,1.83,-.008,.025,.045,.041,trim)}
 }
 // The fringe sweeps forward while the back of the collar stays clear.
 for(let n=0;n<5;n++){
  const x=(n-2)*.047
  const lock=ell(body,x,1.875,.105,.05,.095,.052,hair)
  lock.rotation.z=.36
 }
 body.scale.setScalar(companion?.94:1)
 return {body,pose:(phase:number,moving:boolean)=>{
  for(let i=0;i<2;i++){const angle=moving?Math.sin(phase+i*Math.PI)*.39:0;legs[i].rotation.x=angle;arms[i].rotation.x=-angle*.75}
 },dispose:()=>{geometries.forEach(g=>g.dispose());materials.forEach(m=>m.dispose())}}
}
