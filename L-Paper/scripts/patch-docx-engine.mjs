#!/usr/bin/env node
// Deterministic CJK layout patch for SuperDoc 1.47.2 (ui/vendor/docx-engine/superdoc.min.js).
//
// SuperDoc 1.47.2 splits text runs only on ASCII space `" "` and only falls back to
// character splitting when a single token exceeds the full line width. On Chinese / CJK
// documents mixed with English words (and Word's default `w:jc="both"` justification):
//   1. Whole Chinese clauses shorter than a line get kicked to the next line, leaving huge gaps.
//   2. `Ige` dumps that entire slack into `word-spacing` across the few ASCII spaces around
//      English terms, stretching them into wide rivers.
//   3. Line breaks ignore CJK kinsoku rules, stranding `，` / `、` / `。` at line starts.
//
// This patch adds:
//   - CJK-aware tokenization with kinsoku (行首/行尾禁則) inside `fJe`
//   - Cross-run kinsoku lookahead so adjacent runs (e.g. "pronation" + "，中足…") never break before `，`
//   - CJK line detection that suppresses space-only justification in both DOM rendering (`kZn`)
//     and caret/hit-test geometry (`lKe`) so cursor and selection stay pixel-aligned.
//
// Pure-Latin paragraphs are unaffected.
import fs from "node:fs";
import path from "node:path";
import vm from "node:vm";
import { fileURLToPath } from "node:url";

export const MARKER = "/* LORE-CJK-PATCH-v1 */";
export const PATCH_TAG = "cjk-layout-1";

// Injected right before `async function fJe(e,t,n){` inside SuperDoc's bundle closure,
// where `Z8`, `ac`, `yp` are already in scope.
const HELPERS = `${MARKER}const _lpCjk=/[\\u2E80-\\u9FFF\\uAC00-\\uD7AF\\uF900-\\uFAFF\\uFE30-\\uFE6F\\uFF00-\\uFFEF\\u3000-\\u303F\\u2014\\u2026]/,_lpNoStart=new Set([..."，。、；：！？）》」』】〉〕〗〙〛％‰…—～·‧．｝］”’,.;:!?)]}"]),_lpNoEnd=new Set([..."（《「『【〈〔〖〘〚([{\\u201c\\u2018｛［"]);function _lpSplitWord(w){if(!_lpCjk.test(w))return[w];const cs=Array.from(w),raw=[];let asc="";const flush=()=>{if(asc){raw.push(asc);asc=""}};for(let i=0;i<cs.length;i++){const ch=cs[i];if(_lpCjk.test(ch)||_lpNoStart.has(ch)&&!asc||_lpNoEnd.has(ch)&&!asc){flush();raw.push(ch)}else if(_lpNoEnd.has(ch)&&(i+1<cs.length&&_lpCjk.test(cs[i+1]))){flush();raw.push(ch)}else{asc+=ch}}flush();const a=[];let hold="";for(let i=0;i<raw.length;i++){const s=raw[i];if(s.length===1&&_lpNoEnd.has(s)&&i<raw.length-1)hold+=s;else{a.push(hold+s);hold=""}}if(hold)a.push(hold);const out=[];for(let i=0;i<a.length;i++){const s=a[i];if(s.length===1&&_lpNoStart.has(s)&&out.length>0)out[out.length-1]+=s;else out.push(s)}return out}function _lpTok(ot){const raw=ot.split(" ");let last=-1;for(let i=raw.length-1;i>=0;i--)if(raw[i]!==""){last=i;break}const ge=[];for(let i=0;i<raw.length;i++){const w=raw[i];if(w===""){ge.push({t:"",s:!1});continue}const hasSp=i<last,parts=_lpSplitWord(w);for(let j=0;j<parts.length;j++)ge.push({t:parts[j],s:hasSp&&j===parts.length-1})}let Re=-1;for(let i=ge.length-1;i>=0;i--)if(ge[i].t!==""){Re=i;break}return{_ge:ge,_Re:Re}}function _lpNextGlueW(Z,oe,Ze,n,r){let k=oe+1;while(k<Z.length&&Z8(Z[k])&&(!Z[k].text||Z[k].text.length===0))k++;const nx=Z[k];if(!nx||!Z8(nx)||typeof nx.text!=="string"||!nx.text.length||nx.text[0]===" "||nx.text[0]==="\\t")return 0;const ncs=Array.from(nx.text);let pref="";for(let i=0;i<ncs.length&&_lpNoStart.has(ncs[i]);i++)pref+=ncs[i];if(pref)return ac(pref,yp(nx,n).font,r,nx,0);const zcs=Array.from(Ze),lastCh=zcs[zcs.length-1];if(lastCh&&_lpNoEnd.has(lastCh)){const firstSeg=nx.text.split(/[ \\t]/)[0];if(!firstSeg)return 0;const u0=_lpSplitWord(firstSeg)[0];return u0?ac(u0,yp(nx,n).font,r,nx,0):0}return 0}function _lpLineHasCjk(ln,Z){if(!ln)return!1;let cjk=0,nonSp=0;for(let ri=ln.fromRun;ri<=ln.toRun;ri++){const rn=Z[ri];if(!rn||typeof rn.text!=="string")continue;const a=ri===ln.fromRun?ln.fromChar:0,b=ri===ln.toRun?ln.toChar:rn.text.length,tx=rn.text.slice(a,b);for(let k=0;k<tx.length;k++){const ch=tx[k];if(ch===" "||ch==="\\u00a0"||ch==="\\t")continue;nonSp++;if(_lpCjk.test(ch))cjk++}}return cjk>0&&(cjk>=4||cjk*5>=nonSp||(ln.spaceCount??0)<=4)}function _lpMarkLines(f,Z){for(let i=0;i<f.length;i++)if(_lpLineHasCjk(f[i],Z))f[i]._lpNoWordJustify=!0}`;

const REPLACEMENTS = [
  [
    "helpers before fJe",
    `async function fJe(e,t,n){`,
    `${HELPERS}async function fJe(e,t,n){`,
  ],
  [
    "tokenize with CJK + kinsoku",
    `const ge=ot.split(" ");let Re=-1;for(let Ae=ge.length-1;Ae>=0;Ae-=1)if(ge[Ae]!==""){Re=Ae;break}`,
    `const{_ge:ge,_Re:Re}=_lpTok(ot);`,
  ],
  [
    "unpack token object",
    `for(let Ae=0;Ae<ge.length;Ae++){const Ze=ge[Ae];if(Ze===""){`,
    `for(let Ae=0;Ae<ge.length;Ae++){const _tk=ge[Ae],Ze=_tk.t;if(Ze===""){`,
  ],
  [
    "use token trailing-space flag",
    `const fe=Le,Ye=ac(Ze,Te,r,ne,fe),ze=Ae<Re,Qe=Le+Ze.length,`,
    `const fe=Le,Ye=ac(Ze,Te,r,ne,fe),ze=_tk.s,Qe=Le+Ze.length,`,
  ],
  [
    "cross-run kinsoku lookahead and skip CJK negative squeeze",
    `let jt=!ye&&F.width+an+Ye>At&&F.width>0&&!Lr,Bt=null;if(jt&&wn&&!(ae&&Ae===Re&&oe===Z.length-1)){`,
    `const _nxW=ae&&Ae===ge.length-1&&!ze?_lpNextGlueW(Z,oe,Ze,n,r):0;let jt=!ye&&F.width+an+Ye+(_nxW>0&&Ye+_nxW<=F.maxWidth?_nxW:0)>At&&F.width>0&&!Lr,Bt=null;if(jt&&wn&&!(_lpCjk.test(Ze)||_lpLineHasCjk(F,Z))&&!(ae&&Ae===Re&&oe===Z.length-1)){`,
  ],
  [
    "mark CJK lines before returning paragraph layout",
    `return{kind:"paragraph",lines:f,totalHeight:f.reduce((oe,ne)=>oe+ne.lineHeight,0),...u?{marker:u}:{},...U?{dropCap:U}:{}}}`,
    `return _lpMarkLines(f,Z),{kind:"paragraph",lines:f,totalHeight:f.reduce((oe,ne)=>oe+ne.lineHeight,0),...u?{marker:u}:{},...U?{dropCap:U}:{}}}`,
  ],
  [
    "skip ASCII wordSpacing justification on CJK lines in DomPainter kZn",
    `skipJustifyOverride:i||A});`,
    `skipJustifyOverride:i||A||t._lpNoWordJustify===!0});`,
  ],
  [
    "skip ASCII wordSpacing justification on CJK lines in hit-test lKe",
    `paragraphEndsWithLineBreak:i??f,skipJustifyOverride:s}))return{extraPerSpace:0,totalSpaces:0};`,
    `paragraphEndsWithLineBreak:i??f,skipJustifyOverride:s||t._lpNoWordJustify===!0}))return{extraPerSpace:0,totalSpaces:0};`,
  ],
];

export function patchSource(src) {
  if (src.includes(MARKER)) return { code: src, alreadyPatched: true };
  let out = src;
  for (const [label, from, to] of REPLACEMENTS) {
    const first = out.indexOf(from);
    if (first === -1) throw new Error(`patch-docx-engine: anchor not found (${label})`);
    if (out.indexOf(from, first + 1) !== -1) throw new Error(`patch-docx-engine: anchor not unique (${label})`);
    out = out.slice(0, first) + to + out.slice(first + from.length);
  }
  // Syntax check the patched bundle without executing it.
  new vm.Script(out, { filename: "superdoc.min.js" });
  return { code: out, alreadyPatched: false };
}

// Run as CLI when executed directly.
if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const target = process.argv[2] || path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../ui/vendor/docx-engine/superdoc.min.js");
  const src = fs.readFileSync(target, "utf8");
  const { code, alreadyPatched } = patchSource(src);
  if (alreadyPatched) {
    console.log(`docx-engine already patched (${PATCH_TAG}): ${target}`);
  } else {
    fs.writeFileSync(target, code, "utf8");
    console.log(`patched docx-engine (${PATCH_TAG}): ${target}`);
  }
}
