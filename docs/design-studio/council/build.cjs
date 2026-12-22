// node build.cjs <directory containing three and esbuild> [output directory]
// Package a private, standalone demo. The production room and its event loop are untouched.
const fs=require("node:fs"),path=require("node:path"),crypto=require("node:crypto");
const modules=path.resolve(process.argv[2]||"node_modules");
const out=path.resolve(process.argv[3]||path.join(__dirname,"../../../private/design-preview/council"));
const esbuild=require(path.join(modules,"esbuild"));
process.chdir(__dirname);
const read=name=>fs.readFileSync(name,"utf8");
const web="../../../L-Council/web/",shared="../../../commons/ui/";
const css=[shared+"theme.css",shared+"base.css",web+"room.css","study.css"].map(read).join("\n");
const room=read(web+"room.js");
const anchor='const ctx = canvas.getContext("2d");';
if(room.split(anchor).length!==2)throw Error("Check Room drawing hook");
const drawing=room.replace(anchor,`if(window.gameFrame?.({stage,view,W,H,seatNodes,seatPos,tableRot,wrapDeg,span,focusId,now,beamPin,box}))return;
      ${anchor}`);
const engine=esbuild.buildSync({absWorkingDir:__dirname,entryPoints:["world.js"],nodePaths:[modules],format:"iife",minify:true,bundle:true,write:false,target:"es2022"}).outputFiles[0].text;
const scripts=[read(shared+"theme.js"),read(shared+"icons.js"),drawing,engine,read("meeting.js"),read("portraits.js"),read("pool.js")].map(s=>s.replaceAll("</script>","< /script>"));
const hashes=scripts.map(s=>"'sha256-"+crypto.createHash("sha256").update(s).digest("base64")+"'").join(" ");
const tag=s=>"<script>"+s+"</script>";
const html=read("study.html").replace("@HASHES@",()=>hashes).replace("@STYLE@",()=>css).replace("@THEME@",()=>tag(scripts.shift())).replace("@JS@",()=>scripts.map(tag).join("\n")).replace("@LICENSE@",()=>read(path.join(modules,"three/LICENSE")));
fs.mkdirSync(out,{recursive:true});fs.writeFileSync(path.join(out,"Council.html"),html);
