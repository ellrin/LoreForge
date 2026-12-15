// Build with three@0.187.0 and esbuild@0.28.2 installed locally.
// The webview uses only the offline bundle, including the Three.js license.
const fs = require("node:fs");
const path = require("node:path");
const {buildSync}=require("esbuild");
const threeRoot=path.dirname(path.dirname(require.resolve("three")));
const read = file => fs.readFileSync(path.join(threeRoot,file),"utf8");
if (JSON.parse(read("package.json")).version !== "0.187.0") throw new Error("Use three@0.187.0");
buildSync({
  absWorkingDir:__dirname,
  entryPoints:["stage.mjs"],nodePaths:[path.dirname(threeRoot)],
  outfile:"../web/stage.min.js",bundle:true,format:"iife",minify:true,target:"es2022",supported:{"template-literal":false},
  banner:{js:"/*\n"+read("LICENSE")+"\n*/"},
});
