import { useEffect, useRef } from 'react'
import * as T from 'three'
import { makeWalker } from './Avatar'

type Props = {light:boolean;onUnavailable:()=>void;onNear:(value:boolean)=>void}
export default function Roam({light,onUnavailable,onNear}:Props) {
 const host=useRef<HTMLDivElement>(null)
 useEffect(()=>{
  const el=host.current!
  let renderer:T.WebGLRenderer
  try {renderer=new T.WebGLRenderer({antialias:true,alpha:false,powerPreference:'low-power'})}
  catch {onUnavailable();return}
  renderer.setPixelRatio(Math.min(devicePixelRatio,1.6))
  el.append(renderer.domElement)
  const scene=new T.Scene(), camera=new T.PerspectiveCamera(48,1,.1,125)
  const sky=light?0xb3dcde:0x172f40
  scene.background=new T.Color(sky); scene.fog=new T.FogExp2(sky,light?.018:.026)
  const paint=(color:T.ColorRepresentation,emissive:T.ColorRepresentation=0x000000)=>new T.MeshStandardMaterial({color,emissive,roughness:.64,metalness:.23})
  const palette=getComputedStyle(document.documentElement)
  const cyan=palette.getPropertyValue('--accent-2').trim()||'#4fd8ff'
  const pink=palette.getPropertyValue('--accent').trim()||'#ff5fa2'
  const materials={
   road:paint(light?0xc5c4b0:0x253844),wall:paint(light?0xe9ddba:0x303e52),
   frame:paint(light?0x9eb6ad:0x182739),cyan:paint(cyan,cyan),pink:paint(pink,pink),
   warm:paint(0xffd185,0xa86619),black:paint(0x222735),yellow:paint(0xfac438),skin:paint(0xffcda8)
  }
  const box=new T.BoxGeometry(), grid=new T.GridHelper(96,48,light?0x859d92:0x354550,light?0x9db4ab:0x344750)
  scene.add(grid)
  const cubes=new Map<T.Material,T.Matrix4[]>()
  const temp=new T.Object3D()
  const block=(x:number,y:number,z:number,w:number,h:number,d:number,mat:T.Material)=>{
   temp.position.set(x,y,z);temp.scale.set(w,h,d);temp.updateMatrix()
   if(!cubes.has(mat))cubes.set(mat,[])
   cubes.get(mat)!.push(temp.matrix.clone())
  }
  block(0,-.22,0,75,.4,94,materials.road)
  // A clear pedestrian axis through parallel blocks ends at the lit tower entrance.
  for(const side of [-1,1])for(let i=0;i<11;i++){
   const z=30-i*6.5,h=6+(i*7+(side+1)*3)%13
   const x=side*(8.8+(i%2)*.4)
   block(x,h/2,z,5.5,h,5.6,materials.wall)
   block(x,h+.4,z,4.6,.8,4.8,materials.frame)
   block(x-side*2.9,2.9,z,1.25,.35,5.9,materials.frame)
   block(x-side*2.83,2.1,z+1.7,.14,1.4,.48,i%3?materials.cyan:materials.pink)
   for(let f=4;f<h;f+=2)for(let j=-1;j<=1;j++)block(x-side*2.76,f,z+j*1.7,.08,.45,.86,(f+i+j)%3?materials.frame:materials.warm)
   block(side*14,9+i%5,z-1,5,18+i%10,6,materials.frame)
  }
  for(const side of [-1,1]){
   block(side*2.6,.017,0,.07,.03,67,materials.cyan)
   block(side*4.6,8,-19,4,16,5,materials.wall)
   block(side*2.65,2.55,-16.3,.16,5,.3,materials.cyan)
  }
  block(0,11,-19,13,12,5,materials.wall)
  block(0,5.12,-16.4,5.5,.18,.4,materials.cyan)
  block(0,2.35,-20,4.9,4.7,.4,materials.warm)
  for(let i=0;i<3;i++)block(0,8+i*.55,-16.45,2.6-i*.55,.13,.2,materials.cyan)
  for(const [mat,transforms] of cubes){
   const inst=new T.InstancedMesh(box,mat,transforms.length)
   transforms.forEach((m,i)=>inst.setMatrixAt(i,m));scene.add(inst)
  }
  const lead=makeWalker(), echo=makeWalker(true), player=lead.body
  scene.add(player,echo.body);player.position.set(0,0,12);player.rotation.y=Math.PI
  echo.body.position.set(1.4,0,11.4);echo.body.rotation.y=Math.PI
  scene.add(new T.HemisphereLight(light?0xf8f7dd:0xbbdaff,light?0xa2b2a3:0x67678c,light?2.5:1.8))
  const sun=new T.DirectionalLight(light?0xfff2c3:0x92bfff,2.4);sun.position.set(-7,13,9);scene.add(sun)
  const target=new T.Vector3(), gaze=new T.Vector3(), dest=new T.Vector3()
  const resize=()=>{renderer.setSize(el.clientWidth,el.clientHeight);camera.aspect=el.clientWidth/Math.max(1,el.clientHeight);camera.updateProjectionMatrix()}
  const observer=new ResizeObserver(resize);observer.observe(el);resize()
  const keys=new Set<string>()
  const valid=['w','a','s','d','arrowup','arrowdown','arrowleft','arrowright']
  let walking=false, wasNear=false,frame=0,last=0
  const keyDown=(e:KeyboardEvent)=>{if(valid.includes(e.key.toLowerCase())&&!document.querySelector('dialog[open]')){e.preventDefault();keys.add(e.key.toLowerCase());walking=false}}
  const keyUp=(e:KeyboardEvent)=>keys.delete(e.key.toLowerCase())
  const clear=()=>keys.clear()
  const ray=new T.Raycaster(), ground=new T.Plane(new T.Vector3(0,1,0),0)
  const point=(e:PointerEvent)=>{
   const r=el.getBoundingClientRect()
   ray.setFromCamera(new T.Vector2(2*(e.clientX-r.left)/r.width-1,1-2*(e.clientY-r.top)/r.height),camera)
   if(!ray.ray.intersectPlane(ground,dest))return
   dest.x=T.MathUtils.clamp(dest.x,-4.8,4.8);dest.z=T.MathUtils.clamp(dest.z,-15,24);walking=true
  }
  camera.position.set(2.4,4.3,19)
  const cam=new T.Vector3(), follow=new T.Vector3()
  function draw(now:number) {
   frame=requestAnimationFrame(draw)
   if(document.hidden||now-last<1000/34)return
   const dt=Math.min(.08,(now-last)/1000);last=now
   const p=player.position
   target.set(0,0,0)
   if(!document.querySelector('dialog[open]')){
    target.x=Number(keys.has('d')||keys.has('arrowright'))-Number(keys.has('a')||keys.has('arrowleft'))
    target.z=Number(keys.has('s')||keys.has('arrowdown'))-Number(keys.has('w')||keys.has('arrowup'))
    if(walking){target.copy(dest).sub(p);if(target.length()<.18){walking=false;target.set(0,0,0)}}
   }
   if(target.lengthSq()>.0001){target.normalize();p.addScaledVector(target,dt*6.2);player.rotation.y=Math.atan2(target.x,target.z);lead.pose(now*.012,true)}
   else lead.pose(0,false)
   p.x=T.MathUtils.clamp(p.x,-4.8,4.8);p.z=T.MathUtils.clamp(p.z,-15,24)
   follow.set(T.MathUtils.clamp(p.x+1.45,-4.8,4.8),0,p.z+.8)
   const partnerMoving=echo.body.position.distanceToSquared(follow)>.035
   if(partnerMoving){echo.body.rotation.y=Math.atan2(follow.x-echo.body.position.x,follow.z-echo.body.position.z);echo.body.position.lerp(follow,1-Math.exp(-dt*2.9))}
   else echo.body.rotation.y=player.rotation.y
   echo.pose(now*.012+.9,partnerMoving)
   const near=p.z< -11 && Math.abs(p.x)<3.3
   if(near!==wasNear){onNear(near);wasNear=near}
   cam.set(p.x*.63+1.25,4.2,p.z+6.6);camera.position.lerp(cam,1-Math.exp(-dt*7))
   gaze.set(p.x*.8,1.9,p.z-2.5);camera.lookAt(gaze)
   renderer.render(scene,camera)
  }
  addEventListener('keydown',keyDown);addEventListener('keyup',keyUp);addEventListener('blur',clear)
  el.addEventListener('pointerdown',point)
  const lost=(e:Event)=>{e.preventDefault();onUnavailable()}
  renderer.domElement.addEventListener('webglcontextlost',lost)
  frame=requestAnimationFrame(draw)
  return ()=>{
   cancelAnimationFrame(frame);observer.disconnect()
   removeEventListener('keydown',keyDown);removeEventListener('keyup',keyUp);removeEventListener('blur',clear);el.removeEventListener('pointerdown',point)
   renderer.domElement.removeEventListener('webglcontextlost',lost)
   scene.traverse(obj=>{if(obj instanceof T.InstancedMesh)obj.dispose()})
   lead.dispose();echo.dispose();box.dispose();grid.dispose();Object.values(materials).forEach(m=>m.dispose())
   renderer.dispose(); renderer.forceContextLoss();renderer.domElement.remove();onNear(false)
  }
 },[light,onNear,onUnavailable])
 return <div className="lc-roamcanvas" ref={host} aria-label="可步行的 3D 街區，使用 WASD 或點地前往調度塔"/>
}
